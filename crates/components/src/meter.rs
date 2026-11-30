//! Meter: a level or gain-reduction meter fed with plain `f32` dB values every frame.
//!
//! The host keeps a [`MeterFeed`], writes levels into it (no `cx`, no allocation) and calls
//! [`MeterFeed::publish`], which notifies the meter's bar view alone. The bars read the shared
//! cell while they render and paint in one canvas; the scale, the LUFS readout and the
//! host's own views are not rendered again. Decay and peak hold are pure functions of time
//! ([`ChannelState`]), so they look the same at any frame rate, and the bars keep animating
//! a decay on their own after the host stops feeding.
//!
//! ```ignore
//! let meter = Meter::new(MeterOptions::stereo(), cx);
//! let feed = meter.read(cx).feed();
//! // every audio frame:
//! feed.set_stereo(Level::new(peak_l, rms_l), Level::new(peak_r, rms_r));
//! feed.publish(cx);
//! ```
//!
//! The clip latch resets on a click on the bars, or with the `reset_clip` bus action once the
//! meter is registered ([`Meter::register`]), so shortcuts and scripts can reset it too.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, AppContext, Bounds, ContentMask, Context, Element, ElementId, Entity, EntityId,
    EventEmitter, GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, Length,
    MouseButton, ParentElement, Pixels, Render, SharedString, Style, Styled, WeakEntity, Window,
    div, point, prelude::*, px, relative, size,
};
use guiraffe_core::{
    ColorName, GuiraffeTheme, Rgb, Scheme,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Source,
    },
    readable_shade,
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

/// How the display follows the input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ballistics {
    /// How fast the peak bar falls, in dB per second.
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
            fall_db_per_s: 24.0,
            hold_s: 1.5,
            hold_fall_db_per_s: 12.0,
            clip_db: 0.0,
        }
    }
}

/// A channel's displayed state. Values are anchored at a time and evaluated from it, so the
/// display at time `t` depends only on the inputs and `t`, never on how often it was sampled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelState {
    peak: f32,
    peak_at: f64,
    hold: f32,
    hold_at: f64,
    pub rms: f32,
    pub clipped: bool,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            peak: f32::NEG_INFINITY,
            peak_at: 0.0,
            hold: f32::NEG_INFINITY,
            hold_at: 0.0,
            rms: f32::NEG_INFINITY,
            clipped: false,
        }
    }
}

impl ChannelState {
    /// The falling peak at time `now` (seconds), before any new input.
    pub fn peak_at(&self, now: f64, b: &Ballistics) -> f32 {
        let dt = (now - self.peak_at).max(0.0) as f32;
        self.peak - b.fall_db_per_s * dt
    }

    /// The peak-hold tick at time `now`: held for `hold_s`, then falling.
    pub fn hold_at(&self, now: f64, b: &Ballistics) -> f32 {
        let released = self.hold_at + f64::from(b.hold_s);
        let dt = (now - released).max(0.0) as f32;
        (self.hold - b.hold_fall_db_per_s * dt).max(self.peak_at(now, b))
    }

    /// Take `input` at time `now`. Pure: returns the next state.
    pub fn advance(self, input: Level, now: f64, b: &Ballistics) -> Self {
        let mut next = self;
        if !input.peak.is_nan() && input.peak >= self.peak_at(now, b) {
            next.peak = input.peak;
            next.peak_at = now;
        }
        if !input.peak.is_nan() && input.peak >= self.hold_at(now, b) {
            next.hold = input.peak;
            next.hold_at = now;
        }
        next.rms = if input.rms.is_nan() {
            self.rms
        } else {
            input.rms
        };
        next.clipped |= input.peak >= b.clip_db;
        next
    }

    /// Whether anything would still move at `now` without new input.
    pub fn animating(&self, now: f64, floor: f32, b: &Ballistics) -> bool {
        self.peak_at(now, b) > floor || self.hold_at(now, b) > floor
    }

    pub fn reset_clip(&mut self) {
        self.clipped = false;
    }
}

/// Bar direction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

/// What the bars show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MeterMode {
    /// Peak and RMS levels, filling from the bottom (left).
    Level,
    /// Gain reduction in dB, filling from the top (right) over `0..=range_db`.
    GainReduction { range_db: f32 },
}

/// A colour band of the scale: levels below `below_db` use `color` (a theme color name).
///
/// By default the zone paints the shade of `color` nearest the theme's filled shade that
/// clears 3:1 on the meter's well (WCAG 1.4.11). `shade_light`/`shade_dark` pick exact
/// shades per scheme, and `rgb` an exact colour; both are used as given.
///
/// Yellow has no shade that clears 3:1 on a light well (its darkest is 2.3:1 on gray 3), so
/// the default middle zone is orange; a yellow zone in the light scheme stays below 3:1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterZone {
    pub below_db: f32,
    pub color: ColorName,
    pub shade_light: Option<u8>,
    pub shade_dark: Option<u8>,
    pub rgb: Option<Rgb>,
}

impl MeterZone {
    pub const fn new(below_db: f32, color: ColorName) -> Self {
        Self {
            below_db,
            color,
            shade_light: None,
            shade_dark: None,
            rgb: None,
        }
    }
    /// Exact shades of `color` per scheme.
    pub const fn shades(mut self, light: u8, dark: u8) -> Self {
        self.shade_light = Some(light);
        self.shade_dark = Some(dark);
        self
    }
    /// An exact colour in both schemes.
    pub const fn rgb(mut self, rgb: Rgb) -> Self {
        self.rgb = Some(rgb);
        self
    }
}

/// The minimum contrast of a meter's ink on its well (WCAG 1.4.11, non-text indicators).
pub const METER_INK_CONTRAST: f32 = 3.0;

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
    /// Bands from the bottom up; levels above the last band use `clip_color`.
    pub zones: Vec<MeterZone>,
    pub clip_color: ColorName,
    /// The track behind the bars; `None` uses the theme's sunken surface.
    pub well: Option<Rgb>,
    pub ballistics: Ballistics,
    /// dB marks drawn beside the bars (empty: no scale).
    pub ticks: Vec<f32>,
    /// Show a LUFS readout slot.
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
                MeterZone::new(-6.0, ColorName::Green),
                MeterZone::new(0.0, ColorName::Orange),
            ],
            clip_color: ColorName::Red,
            well: None,
            ballistics: Ballistics::default(),
            ticks: vec![0.0, -6.0, -12.0, -24.0, -48.0],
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

    pub fn with_lufs(mut self) -> Self {
        self.lufs = true;
        self
    }

    /// `db` as a fraction of the scale, clamped to `0..=1`.
    pub fn unit(&self, db: f32) -> f32 {
        if !db.is_finite() {
            return if db > 0.0 { 1.0 } else { 0.0 };
        }
        ((db - self.floor_db) / (self.ceiling_db - self.floor_db)).clamp(0.0, 1.0)
    }

    /// The zone color for a level.
    pub fn zone(&self, db: f32) -> ColorName {
        self.zones
            .iter()
            .find(|z| db < z.below_db)
            .map_or(self.clip_color, |z| z.color)
    }
}

/// The shared cell a host writes and the bars read. Plain `Cell`s: no locking, no
/// allocation per write.
struct MeterCell {
    levels: [Cell<Level>; 2],
    /// Set by every write, cleared by the bars' render: a fed meter needs no animation
    /// frame of its own.
    written: Cell<bool>,
    gain_reduction: Cell<f32>,
    lufs: Cell<Option<f32>>,
}

/// The host's handle: write levels, then [`MeterFeed::publish`] once per frame.
#[derive(Clone)]
pub struct MeterFeed {
    cell: Rc<MeterCell>,
    bars: EntityId,
    lufs: Option<EntityId>,
}

impl MeterFeed {
    /// Channel `channel`'s level (0 or 1).
    pub fn set(&self, channel: usize, level: Level) {
        if let Some(c) = self.cell.levels.get(channel) {
            c.set(level);
            self.cell.written.set(true);
        }
    }

    pub fn set_stereo(&self, left: Level, right: Level) {
        self.set(0, left);
        self.set(1, right);
    }

    /// Gain reduction in dB (positive).
    pub fn set_gain_reduction(&self, db: f32) {
        self.cell.gain_reduction.set(db);
        self.cell.written.set(true);
    }

    /// Integrated loudness for the readout, or `None` to clear it. The readout repaints only
    /// when the value changes.
    pub fn set_lufs(&self, lufs: Option<f32>, cx: &mut App) {
        let rounded = lufs.map(|l| (l * 10.0).round() / 10.0);
        if self.cell.lufs.replace(rounded) != rounded
            && let Some(id) = self.lufs
        {
            cx.notify(id);
        }
    }

    /// Ask the bars, and only the bars, to repaint with the levels written since.
    pub fn publish(&self, cx: &mut App) {
        cx.notify(self.bars);
    }
}

/// Emitted when the clip latch is reset (by a click or the `reset_clip` action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipReset;

/// The bar view: reads the cell, advances the ballistics and paints. The only part of a
/// meter that renders per frame.
pub(crate) struct MeterBars {
    cell: Rc<MeterCell>,
    options: Rc<MeterOptions>,
    states: [ChannelState; 2],
    /// Time zero for the ballistics.
    epoch: std::time::Instant,
    /// Theme colors resolved for the current theme: zones, clip, gain reduction, track.
    colors: Option<(GuiraffeTheme, Colors)>,
}

#[derive(Clone, Copy)]
struct Colors {
    zones: [(f32, Hsla); 4],
    clip: Hsla,
    gr: Hsla,
    track: Hsla,
}

/// What the bar canvas paints this frame (copied into the paint closure; no allocation).
#[derive(Clone, Copy)]
struct Frame {
    channels: usize,
    peaks: [f32; 2],
    holds: [f32; 2],
    rms: [f32; 2],
    clipped: bool,
    gain_reduction: f32,
}

impl MeterBars {
    /// Seconds since the meter was made, on the executor's clock (deterministic in tests).
    fn now(&self, cx: &App) -> f64 {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.epoch)
            .as_secs_f64()
    }

    fn reset_clip(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.states.iter().any(|s| s.clipped);
        for s in &mut self.states {
            s.reset_clip();
        }
        if was {
            cx.notify();
        }
        was
    }

    pub(crate) fn states(&self) -> &[ChannelState; 2] {
        &self.states
    }
}

impl Render for MeterBars {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = &*self.options;
        let now = self.now(cx);
        let (frame, animating) = advance(&self.cell, options, &mut self.states, now);
        // Keep the decay moving after the host stops publishing.
        if animating && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let theme = GuiraffeTheme::global(cx);
        let colors = match &self.colors {
            Some((seen, colors)) if seen == theme => *colors,
            _ => {
                let colors = resolve_colors(theme, options);
                self.colors = Some((theme.clone(), colors));
                colors
            }
        };
        BarsElement {
            options: self.options.clone(),
            frame,
            zones: colors.zones,
            clip: colors.clip,
            gr: colors.gr,
            track: colors.track,
        }
    }
}

/// Take a meter's input at `now`: the frame to paint and whether a decay is still moving.
/// Input is taken once: with nothing written since the last render, the peak falls and the
/// RMS stays (a stale reading never latches the clip again).
fn advance(
    cell: &MeterCell,
    options: &MeterOptions,
    states: &mut [ChannelState; 2],
    now: f64,
) -> (Frame, bool) {
    let b = options.ballistics;
    let mut frame = Frame {
        channels: options.channels.clamp(1, 2),
        peaks: [f32::NEG_INFINITY; 2],
        holds: [f32::NEG_INFINITY; 2],
        rms: [f32::NEG_INFINITY; 2],
        clipped: false,
        gain_reduction: cell.gain_reduction.get(),
    };
    let mut animating = false;
    let fresh = cell.written.replace(false);
    for (i, slot) in states.iter_mut().enumerate().take(frame.channels) {
        let input = if fresh {
            cell.levels[i].get()
        } else {
            Level::new(f32::NEG_INFINITY, f32::NAN)
        };
        let state = slot.advance(input, now, &b);
        *slot = state;
        frame.peaks[i] = state.peak_at(now, &b);
        frame.holds[i] = state.hold_at(now, &b);
        frame.rms[i] = state.rms;
        frame.clipped |= state.clipped;
        animating |= state.animating(now, options.floor_db, &b);
    }
    (frame, animating)
}

fn new_cell() -> Rc<MeterCell> {
    Rc::new(MeterCell {
        levels: [Cell::new(Level::SILENT), Cell::new(Level::SILENT)],
        written: Cell::new(false),
        gain_reduction: Cell::new(0.0),
        lufs: Cell::new(None),
    })
}

/// The meter's well: `MeterOptions::well`, else the theme's sunken surface.
pub fn meter_well(theme: &GuiraffeTheme, options: &MeterOptions) -> Rgb {
    options.well.unwrap_or_else(|| theme.surfaces().sunken)
}

/// The colour a zone paints on `well` (see [`MeterZone`]).
pub fn zone_color(theme: &GuiraffeTheme, zone: &MeterZone, well: Rgb) -> Rgb {
    let shade = match theme.scheme {
        Scheme::Light => zone.shade_light,
        Scheme::Dark => zone.shade_dark,
    };
    match (zone.rgb, shade) {
        (Some(rgb), _) => rgb,
        (None, Some(shade)) => zone.color.shade(shade),
        (None, None) => readable(theme, zone.color, well),
    }
}

fn readable(theme: &GuiraffeTheme, color: ColorName, well: Rgb) -> Rgb {
    let preferred = theme.resolve_ctx().filled_shade();
    readable_shade(color, preferred, well, METER_INK_CONTRAST)
}

fn resolve_colors(theme: &GuiraffeTheme, options: &MeterOptions) -> Colors {
    let well = meter_well(theme, options);
    let clip = readable(theme, options.clip_color, well).to_hsla();
    let mut zones = [(f32::INFINITY, clip); 4];
    for (slot, z) in zones.iter_mut().zip(options.zones.iter().take(3)) {
        *slot = (z.below_db, zone_color(theme, z, well).to_hsla());
    }
    Colors {
        zones,
        clip,
        gr: readable(theme, ColorName::Orange, well).to_hsla(),
        track: well.to_hsla(),
    }
}

/// The bars as one element: a plain struct the frame arena holds, so a render allocates
/// nothing on the heap (a `canvas` would box its closures).
struct BarsElement {
    options: Rc<MeterOptions>,
    frame: Frame,
    zones: [(f32, Hsla); 4],
    clip: Hsla,
    gr: Hsla,
    track: Hsla,
}

impl IntoElement for BarsElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for BarsElement {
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
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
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
        _: &mut Window,
        _: &mut App,
    ) {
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
        paint(
            bounds,
            &self.options,
            self.frame,
            self.zones,
            self.clip,
            self.gr,
            self.track,
            window,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    bounds: Bounds<Pixels>,
    options: &MeterOptions,
    frame: Frame,
    zones: [(f32, Hsla); 4],
    clip: Hsla,
    gr: Hsla,
    track: Hsla,
    window: &mut Window,
) {
    let vertical = options.orientation == Orientation::Vertical;
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let length = if vertical { h } else { w };
    let lanes = frame.channels as f32;
    let gap = 2.0;
    let lane = (if vertical { w } else { h } - gap * (lanes - 1.0)).max(1.0) / lanes;
    // A rectangle along the bar: from fraction `a` to `b` of the length, across lane `i`
    // from fraction `c0` to `c1` of its thickness.
    let rect = |i: usize, a: f32, b: f32, c0: f32, c1: f32, color: Hsla, window: &mut Window| {
        if b <= a {
            return;
        }
        let across = i as f32 * (lane + gap);
        let (x, y, rw, rh) = if vertical {
            (
                across + lane * c0,
                h - b * length,
                lane * (c1 - c0),
                (b - a) * length,
            )
        } else {
            (
                a * length,
                across + lane * c0,
                (b - a) * length,
                lane * (c1 - c0),
            )
        };
        window.paint_quad(gpui_kit::fill(
            Bounds::new(
                bounds.origin + point(px(x), px(y)),
                size(px(rw.max(0.0)), px(rh.max(0.0))),
            ),
            color,
        ));
    };
    for i in 0..frame.channels {
        let mut faint = track;
        faint.a *= 0.6;
        rect(i, 0.0, 1.0, 0.0, 1.0, faint, window);
        match options.mode {
            MeterMode::Level => {
                // Peak: translucent zone bands up to the falling peak; RMS: solid, narrower.
                let mut from = 0.0;
                for (below, color) in zones {
                    let to = options.unit(below.min(options.ceiling_db));
                    let mut tint = color;
                    tint.a *= 0.45;
                    rect(
                        i,
                        from,
                        to.min(options.unit(frame.peaks[i])),
                        0.0,
                        1.0,
                        tint,
                        window,
                    );
                    rect(
                        i,
                        from,
                        to.min(options.unit(frame.rms[i])),
                        0.2,
                        0.8,
                        color,
                        window,
                    );
                    from = to;
                    if to >= 1.0 {
                        break;
                    }
                }
                let hold = options.unit(frame.holds[i]);
                if hold > 0.0 {
                    let color = zones
                        .iter()
                        .find(|(below, _)| frame.holds[i] < *below)
                        .map_or(clip, |z| z.1);
                    let tick = 2.0 / length.max(1.0);
                    rect(i, (hold - tick).max(0.0), hold, 0.0, 1.0, color, window);
                }
            }
            MeterMode::GainReduction { range_db } => {
                let fill = (frame.gain_reduction / range_db.max(0.1)).clamp(0.0, 1.0);
                // From the top (vertical) or the right (horizontal).
                rect(i, 1.0 - fill, 1.0, 0.0, 1.0, gr, window);
            }
        }
    }
    if frame.clipped && options.mode == MeterMode::Level {
        let latch = 4.0 / length.max(1.0);
        for i in 0..frame.channels {
            rect(i, 1.0 - latch, 1.0, 0.0, 1.0, clip, window);
        }
    }
}

/// The LUFS readout: renders only when its value changes.
pub(crate) struct LufsLabel {
    cell: Rc<MeterCell>,
    shown: Option<f32>,
    text: SharedString,
}

impl Render for LufsLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.cell.lufs.get();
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

/// A level or gain-reduction meter (mono or a stereo pair). Renders once; its bars repaint
/// per frame through the [`MeterFeed`].
pub struct Meter {
    options: Rc<MeterOptions>,
    bars: Entity<MeterBars>,
    lufs: Option<Entity<LufsLabel>>,
    feed: MeterFeed,
    id: Option<ControlId>,
    /// The scale's labels, built once.
    marks: Vec<ScaleMark>,
}

impl EventEmitter<ClipReset> for Meter {}

impl Meter {
    pub fn new(options: MeterOptions, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let options = Rc::new(options);
            let cell = new_cell();
            let epoch = cx.background_executor().now();
            let bars = cx.new(|_| MeterBars {
                cell: cell.clone(),
                options: options.clone(),
                states: [ChannelState::default(); 2],
                epoch,
                colors: None,
            });
            let lufs = options.lufs.then(|| {
                cx.new(|_| LufsLabel {
                    cell: cell.clone(),
                    shown: Some(f32::NAN),
                    text: SharedString::default(),
                })
            });
            let feed = MeterFeed {
                cell,
                bars: bars.entity_id(),
                lufs: lufs.as_ref().map(|l| l.entity_id()),
            };
            Self {
                marks: scale_marks(&options),
                options,
                bars,
                lufs,
                feed,
                id: None,
            }
        })
    }

    /// The host's feed: write levels, then publish once per frame.
    pub fn feed(&self) -> MeterFeed {
        self.feed.clone()
    }

    pub fn options(&self) -> &MeterOptions {
        &self.options
    }

    /// Each channel's displayed state as of the last repaint.
    pub fn channel_states(&self, cx: &App) -> [ChannelState; 2] {
        *self.bars.read(cx).states()
    }

    /// Whether the clip latch is set.
    pub fn clipped(&self, cx: &App) -> bool {
        self.bars.read(cx).states.iter().any(|s| s.clipped)
    }

    /// Register on the window's action bus at `path`: `reset_clip` then resets the latch
    /// from shortcuts, scripts or MCP, and a click goes through the bus too.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "meter", Capabilities::ACTIVATE, window, cx);
        view.update(cx, |m, _| m.id = Some(id));
        id
    }

    /// Reset the clip latch (a user action; emits [`ClipReset`] when it was set).
    pub fn reset_clip(&mut self, cx: &mut Context<Self>) -> bool {
        let reset = self.bars.update(cx, |bars, cx| bars.reset_clip(cx));
        if reset {
            cx.emit(ClipReset);
        }
        reset
    }

    fn route_reset(owner: &WeakEntity<Self>, source: Source, window: &mut Window, cx: &mut App) {
        let Some(meter) = owner.upgrade() else { return };
        match meter.read(cx).id {
            Some(id) => {
                ActionBus::dispatch(id, &reset_clip_action(), source, window, cx).ok();
            }
            None => {
                meter.update(cx, |m, cx| m.reset_clip(cx));
            }
        }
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

impl Observe for Meter {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        ControlSnapshot {
            checked: Some(self.clipped(cx)),
            ..Default::default()
        }
    }
}

impl Drive for Meter {
    type Action = ();
    type Output = ();
    fn decode(action: &Action) -> Result<(), ActionError> {
        if action.name.as_ref() == RESET_CLIP
            || action.name.as_ref() == guiraffe_core::protocol::names::ACTIVATE
        {
            Ok(())
        } else {
            Err(ActionError::Unsupported)
        }
    }
    fn apply(&mut self, (): (), _: &mut Window, cx: &mut Context<Self>) -> Result<(), ActionError> {
        self.reset_clip(cx);
        Ok(())
    }
}

/// One label of a meter scale: where it sits along the bar and what it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleMark {
    /// The tick's dB.
    pub db: f32,
    /// Its place along the bar, as [`MeterOptions::unit`] maps it (`0` the floor, `1` the
    /// ceiling).
    pub unit: f32,
    pub label: SharedString,
}

/// The scale labels for `options.ticks`, with the same unit mapping as the bars. Pure; a
/// meter or a [`MeterScale`] builds them once, not per frame. Non-finite ticks are skipped.
pub fn scale_marks(options: &MeterOptions) -> Vec<ScaleMark> {
    options
        .ticks
        .iter()
        .filter(|t| t.is_finite())
        .map(|&db| ScaleMark {
            db,
            unit: options.unit(db),
            label: scale_label(db),
        })
        .collect()
}

/// A tick's label: whole dB, `0` without a sign.
pub fn scale_label(db: f32) -> SharedString {
    let rounded = db.round();
    if rounded == 0.0 {
        SharedString::new_static("0")
    } else {
        format!("{rounded:.0}").into()
    }
}

/// The scale column beside a meter (or a bank): labels placed along the bar by fraction, so a
/// filling meter's scale follows its size.
fn scale_column(o: &MeterOptions, color: Hsla, marks: &[ScaleMark]) -> gpui_kit::Div {
    let vertical = o.orientation == Orientation::Vertical;
    div()
        .relative()
        .flex_none()
        .when(vertical, |d| d.w(px(22.)))
        .when(!vertical, |d| d.h(px(12.)))
        .map(|d| along(d, o))
        .text_size(px(9.))
        .text_color(color)
        .children(marks.iter().map(|m| {
            div()
                .absolute()
                .when(vertical, |d| {
                    d.left(px(3.)).top(relative(1.0 - m.unit)).mt(px(-6.))
                })
                .when(!vertical, |d| d.top_0().left(relative(m.unit)).ml(px(-6.)))
                .child(m.label.clone())
        }))
}

/// Which side of a [`MeterBank`] its shared scale sits on: left or right of a vertical bank,
/// above or below a horizontal one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleSide {
    /// Left (vertical) or above (horizontal).
    #[default]
    Start,
    /// Right (vertical) or below (horizontal).
    End,
}

/// A dB scale column for meters drawn with one [`MeterOptions`]: the labels of
/// `options.ticks`, placed with the meters' unit mapping along their length (fixed or
/// filling). Its own view: it renders when created or when the theme changes, never when
/// levels are published, so it costs nothing per frame. [`MeterBank::set_scale`] puts one
/// beside a bank; [`MeterBank::scale`] hands it to a host that places cells itself.
pub struct MeterScale {
    options: Rc<MeterOptions>,
    marks: Vec<ScaleMark>,
    renders: usize,
}

impl MeterScale {
    pub fn new(options: MeterOptions, cx: &mut App) -> Entity<Self> {
        Self::shared(Rc::new(options), cx)
    }

    fn shared(options: Rc<MeterOptions>, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            marks: scale_marks(&options),
            options,
            renders: 0,
        })
    }

    /// The labels drawn, in tick order.
    pub fn marks(&self) -> &[ScaleMark] {
        &self.marks
    }

    /// How many times the scale has rendered (a gate: publishing levels must not render it).
    #[doc(hidden)]
    pub fn render_count(&self) -> usize {
        self.renders
    }
}

impl Render for MeterScale {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let dim = GuiraffeTheme::global(cx).surfaces().dimmed.to_hsla();
        scale_column(&self.options, dim, &self.marks).debug_selector(|| "meter-scale".into())
    }
}

/// Size a meter part along its bar: the fixed length, or the parent's when filling.
fn along<T: Styled>(d: T, o: &MeterOptions) -> T {
    match (o.fill, o.orientation == Orientation::Vertical) {
        (false, true) => d.h(px(o.length)),
        (false, false) => d.w(px(o.length)),
        (true, true) => d.h_full(),
        (true, false) => d.w_full(),
    }
}

impl Render for Meter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let o = &*self.options;
        let theme = GuiraffeTheme::global(cx);
        let dim = theme.surfaces().dimmed.to_hsla();
        let vertical = o.orientation == Orientation::Vertical;
        let lanes = o.channels.clamp(1, 2) as f32;
        let thick = o.thickness * lanes + 2.0 * (lanes - 1.0);
        let owner = cx.weak_entity();
        let bars = div()
            .id("meter-bars")
            .debug_selector(|| "meter-bars".into())
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                Meter::route_reset(&owner, Source::Pointer, window, cx);
            })
            .flex_none()
            .when(vertical, |d| d.w(px(thick)))
            .when(!vertical, |d| d.h(px(thick)))
            .map(|d| along(d, o))
            .child(self.bars.clone());
        // The scale: labels placed along the bar at their dB.
        let scale = (!o.ticks.is_empty()).then(|| scale_column(o, dim, &self.marks));
        let filled = |d: gpui_kit::Div| match (o.fill, vertical) {
            (false, _) => d,
            (true, true) => d.h_full(),
            (true, false) => d.w_full(),
        };
        div()
            .flex()
            .gap(px(2.))
            .when(vertical, |d| d.flex_col())
            .map(filled)
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .when(!vertical, |d| d.flex_col())
                    .map(filled)
                    .when(o.fill, |d| d.flex_1())
                    .child(bars)
                    .children(scale),
            )
            .children(self.lufs.clone())
    }
}

/// Many meters in one view: a mixer's worth of meters costs one view's repaint per frame,
/// whatever their number. Each meter has its own [`MeterFeed`]; publishing any of them
/// repaints the bank once. The documented choice for mixers. Meters share one
/// [`MeterOptions`] (no LUFS readouts; a shared scale through [`MeterBank::set_scale`]) and sit side by side, or each in
/// a container of the host's own through [`MeterBank::cells`].
pub struct MeterBank {
    options: Rc<MeterOptions>,
    cells: Vec<Rc<MeterCell>>,
    states: Vec<[ChannelState; 2]>,
    /// Reused every render: no allocation per frame.
    frames: Rc<std::cell::RefCell<Vec<Frame>>>,
    epoch: std::time::Instant,
    colors: Option<(GuiraffeTheme, Colors)>,
    gap: f32,
    id: Option<ControlId>,
    /// Set once the host takes the bank's cells ([`MeterBank::cells`]): the bank then paints
    /// each meter where its cell was drawn instead of side by side.
    placed: Option<Rc<Placed>>,
    /// Repaints the bank when a cell moves or goes away.
    _watch: Option<gpui_kit::Task<()>>,
    /// The shared scale view, made on first use ([`MeterBank::scale`]).
    scale: Option<Entity<MeterScale>>,
    /// Where the bank draws its scale beside its meters, if at all.
    scale_side: Option<ScaleSide>,
}

impl EventEmitter<ClipReset> for MeterBank {}

impl MeterBank {
    /// `count` meters drawn with `options`.
    pub fn new(count: usize, options: MeterOptions, cx: &mut App) -> Entity<Self> {
        let epoch = cx.background_executor().now();
        cx.new(|_| Self {
            options: Rc::new(options),
            cells: (0..count).map(|_| new_cell()).collect(),
            states: vec![[ChannelState::default(); 2]; count],
            frames: Rc::new(std::cell::RefCell::new(Vec::with_capacity(count))),
            epoch,
            colors: None,
            gap: 6.0,
            id: None,
            placed: None,
            _watch: None,
            scale: None,
            scale_side: None,
        })
    }

    /// Draw a shared dB scale (the labels of `options.ticks`) beside the bank's meters, on
    /// `side`, aligned with their length; `None` removes it. The scale is a view of its own
    /// ([`MeterScale`]): it renders once, and publishing levels repaints the meters alone.
    /// A bank whose cells are placed ([`MeterBank::cells`]) draws nothing in its own place;
    /// its host puts [`MeterBank::scale`] where it wants it instead.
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
    pub fn scale(view: &Entity<Self>, cx: &mut App) -> Entity<MeterScale> {
        view.update(cx, |bank, cx| bank.scale_view(cx))
    }

    fn scale_view(&mut self, cx: &mut App) -> Entity<MeterScale> {
        match &self.scale {
            Some(scale) => scale.clone(),
            None => {
                let scale = MeterScale::shared(self.options.clone(), cx);
                self.scale = Some(scale.clone());
                scale
            }
        }
    }

    /// The bank's cells, to place one by one in the host's own containers (a mixer strip, a
    /// track header row): [`MeterCells::cell`] is a plain element the host puts anywhere.
    /// The bank still does all the per-frame work: publishing a feed repaints the bank's one
    /// view, which paints every cell where it was last drawn, and the hosts holding the cells
    /// are not rendered again.
    ///
    /// Once the cells are taken the bank draws nothing in its own place: render the bank's
    /// view after the hosts (a later sibling, so its meters paint over their backgrounds) and
    /// where no ancestor clips it; each cell is clipped as its host clips it. When a host
    /// moves a cell (scrolls, resizes), an idle bank repaints it on the next frame; a fed
    /// bank paints it in place on the same frame. A cell the host stops drawing disappears.
    pub fn cells(view: &Entity<Self>, cx: &mut App) -> MeterCells {
        view.update(cx, |bank, cx| {
            let placed = match &bank.placed {
                Some(placed) => placed.clone(),
                None => {
                    let placed = Rc::new(Placed {
                        slots: std::cell::RefCell::new(CellSlots::new(bank.cells.len())),
                        changed: Cell::new(false),
                        waker: Cell::new(None),
                    });
                    let watched = placed.clone();
                    bank._watch = Some(cx.spawn(async move |this, cx| {
                        loop {
                            std::future::poll_fn(|task| {
                                if watched.changed.replace(false) {
                                    std::task::Poll::Ready(())
                                } else {
                                    watched.waker.set(Some(task.waker().clone()));
                                    std::task::Poll::Pending
                                }
                            })
                            .await;
                            if this.update(cx, |_, cx| cx.notify()).is_err() {
                                break;
                            }
                        }
                    }));
                    bank.placed = Some(placed.clone());
                    cx.notify();
                    placed
                }
            };
            MeterCells {
                placed,
                options: bank.options.clone(),
                width: bank.width(),
                count: bank.cells.len(),
                owner: cx.weak_entity(),
            }
        })
    }

    /// Where meter `index`'s cell was last drawn (window coordinates), if it is placed.
    pub fn cell_bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        let placed = self.placed.as_ref()?;
        placed.slots.borrow().place(index).map(|p| p.bounds)
    }

    /// Meter `index`'s feed.
    pub fn feed(&self, index: usize, cx: &Context<Self>) -> Option<MeterFeed> {
        Some(MeterFeed {
            cell: self.cells.get(index)?.clone(),
            bars: cx.entity_id(),
            lufs: None,
        })
    }

    /// Every meter's feed, in order.
    pub fn feeds(view: &Entity<Self>, cx: &App) -> Vec<MeterFeed> {
        let bank = view.read(cx);
        bank.cells
            .iter()
            .map(|cell| MeterFeed {
                cell: cell.clone(),
                bars: view.entity_id(),
                lufs: None,
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Whether meter `index`'s clip latch is set.
    pub fn clipped(&self, index: usize) -> bool {
        self.states
            .get(index)
            .is_some_and(|s| s.iter().any(|c| c.clipped))
    }

    /// Reset meter `index`'s clip latch, or every meter's with `None` (a user action).
    pub fn reset_clip(&mut self, index: Option<usize>, cx: &mut Context<Self>) -> bool {
        let mut reset = false;
        for (i, states) in self.states.iter_mut().enumerate() {
            if index.is_none_or(|n| n == i) {
                for s in states.iter_mut() {
                    reset |= s.clipped;
                    s.reset_clip();
                }
            }
        }
        if reset {
            cx.emit(ClipReset);
            cx.notify();
        }
        reset
    }

    /// Register on the bus: `reset_clip` with a meter index (a number), or `null` for all.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "meter-bank", Capabilities::ACTIVATE, window, cx);
        view.update(cx, |m, _| m.id = Some(id));
        id
    }

    fn route_reset(owner: &WeakEntity<Self>, index: usize, window: &mut Window, cx: &mut App) {
        let Some(bank) = owner.upgrade() else { return };
        match bank.read(cx).id {
            Some(id) => {
                let action = Action {
                    name: SharedString::new_static(RESET_CLIP),
                    payload: Value::Num(index as f64),
                };
                ActionBus::dispatch(id, &action, Source::Pointer, window, cx).ok();
            }
            None => {
                bank.update(cx, |b, cx| b.reset_clip(Some(index), cx));
            }
        }
    }

    fn width(&self) -> f32 {
        let lanes = self.options.channels.clamp(1, 2) as f32;
        self.options.thickness * lanes + 2.0 * (lanes - 1.0)
    }
}

impl Observe for MeterBank {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        let clipped: Vec<usize> = (0..self.len()).filter(|i| self.clipped(*i)).collect();
        ControlSnapshot {
            selected: Some(clipped.into()),
            ..Default::default()
        }
    }
}

impl Drive for MeterBank {
    type Action = Option<usize>;
    type Output = ();
    fn decode(action: &Action) -> Result<Option<usize>, ActionError> {
        if action.name.as_ref() != RESET_CLIP {
            return Err(ActionError::Unsupported);
        }
        match &action.payload {
            Value::Null => Ok(None),
            Value::Num(n) if *n >= 0.0 && n.fract() == 0.0 => Ok(Some(*n as usize)),
            _ => Err(ActionError::Invalid("meter index")),
        }
    }
    fn apply(
        &mut self,
        index: Option<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.reset_clip(index, cx);
        Ok(())
    }
}

impl Render for MeterBank {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.epoch)
            .as_secs_f64();
        let mut animating = false;
        {
            let mut frames = self.frames.borrow_mut();
            frames.clear();
            for (cell, states) in self.cells.iter().zip(self.states.iter_mut()) {
                let (frame, moving) = advance(cell, &self.options, states, now);
                frames.push(frame);
                animating |= moving;
            }
        }
        if animating && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let theme = GuiraffeTheme::global(cx);
        let colors = match &self.colors {
            Some((seen, colors)) if seen == theme => *colors,
            _ => {
                let colors = resolve_colors(theme, &self.options);
                self.colors = Some((theme.clone(), colors));
                colors
            }
        };
        let bank = BankElement {
            options: self.options.clone(),
            frames: self.frames.clone(),
            colors,
            width: self.width(),
            gap: self.gap,
            owner: cx.weak_entity(),
            placed: self.placed.clone(),
        };
        let side = match self.scale_side {
            Some(side) if self.placed.is_none() => side,
            _ => return bank.into_any_element(),
        };
        // The scale is its own view: this render only places it, it never renders again
        // when levels change.
        let scale = self.scale_view(cx);
        let vertical = self.options.orientation == Orientation::Vertical;
        let fill = self.options.fill;
        div()
            .flex()
            .gap(px(2.))
            .when(!vertical, |d| d.flex_col())
            .when(fill && vertical, |d| d.h_full())
            .when(fill && !vertical, |d| d.w_full())
            .when(side == ScaleSide::Start, |d| d.child(scale.clone()))
            .child(bank)
            .when(side == ScaleSide::End, |d| d.child(scale))
            .into_any_element()
    }
}

/// All of a bank's meters as one element.
struct BankElement {
    options: Rc<MeterOptions>,
    frames: Rc<std::cell::RefCell<Vec<Frame>>>,
    colors: Colors,
    width: f32,
    gap: f32,
    owner: WeakEntity<MeterBank>,
    /// Placed cells: paint each where it was drawn, take no room here.
    placed: Option<Rc<Placed>>,
}

/// Depth of a meter's clip area from its top (vertical) or right end (horizontal).
pub const CLIP_AREA: f32 = 12.0;

/// The meter whose clip area holds the bank-local point `(x, y)`, if any. Pure.
pub fn bank_clip_hit(
    (x, y): (f32, f32),
    count: usize,
    width: f32,
    gap: f32,
    length: f32,
    orientation: Orientation,
) -> Option<usize> {
    let (across, along) = match orientation {
        Orientation::Vertical => (x, y),
        Orientation::Horizontal => (y, length - x),
    };
    if !(0.0..=CLIP_AREA).contains(&along) || across < 0.0 {
        return None;
    }
    let step = width + gap;
    let index = (across / step) as usize;
    (index < count && across - index as f32 * step <= width).then_some(index)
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
        let n = self.frames.borrow().len() as f32;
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
        _: &mut Window,
        _: &mut App,
    ) {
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
        if let Some(placed) = &self.placed {
            let c = self.colors;
            let slots = placed.slots.borrow();
            for (i, frame) in self.frames.borrow().iter().enumerate() {
                let Some(place) = slots.place(i) else {
                    continue;
                };
                window.with_content_mask(Some(ContentMask { bounds: place.mask }), |window| {
                    paint(
                        place.bounds,
                        &self.options,
                        *frame,
                        c.zones,
                        c.clip,
                        c.gr,
                        c.track,
                        window,
                    );
                });
            }
            return;
        }
        let vertical = self.options.orientation == Orientation::Vertical;
        let step = self.width + self.gap;
        for (i, frame) in self.frames.borrow().iter().enumerate() {
            let offset = i as f32 * step;
            let origin = if vertical {
                bounds.origin + point(px(offset), px(0.))
            } else {
                bounds.origin + point(px(0.), px(offset))
            };
            let extent = if vertical {
                size(px(self.width), bounds.size.height)
            } else {
                size(bounds.size.width, px(self.width))
            };
            let c = self.colors;
            paint(
                Bounds::new(origin, extent),
                &self.options,
                *frame,
                c.zones,
                c.clip,
                c.gr,
                c.track,
                window,
            );
        }
        // A click in a meter's clip area resets that meter (one listener for the bank).
        let owner = self.owner.clone();
        let (count, width, gap) = (self.frames.borrow().len(), self.width, self.gap);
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
            if let Some(index) = bank_clip_hit(local, count, width, gap, length, orientation) {
                MeterBank::route_reset(&owner, index, window, cx);
            }
        });
    }
}

/// Where a placed cell was last drawn: its bounds and its host's clip, in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CellPlace {
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    place: Option<CellPlace>,
    /// The lease of the cell element drawn last; 0 for none.
    lease: u64,
}

/// Which cell is drawn where. Pure: a cell element records its place on every prepaint under
/// its lease (its element state), and releases it when the host stops drawing it.
#[derive(Debug, Default)]
struct CellSlots {
    slots: Vec<Slot>,
    leases: u64,
}

impl CellSlots {
    fn new(count: usize) -> Self {
        Self {
            slots: vec![Slot::default(); count],
            leases: 0,
        }
    }

    /// A new lease, for a cell drawn for the first time.
    fn lease(&mut self) -> u64 {
        self.leases += 1;
        self.leases
    }

    /// Cell `index` drawn at `place` under `lease`. True when what the bank paints changed.
    fn record(&mut self, index: usize, lease: u64, place: CellPlace) -> bool {
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        let changed = slot.place != Some(place);
        *slot = Slot {
            place: Some(place),
            lease,
        };
        changed
    }

    /// The cell drawn under `lease` is gone: hide it, unless another drawing took it over.
    fn release(&mut self, index: usize, lease: u64) -> bool {
        match self.slots.get_mut(index) {
            Some(slot) if slot.lease == lease && slot.place.is_some() => {
                *slot = Slot::default();
                true
            }
            _ => false,
        }
    }

    fn place(&self, index: usize) -> Option<CellPlace> {
        self.slots.get(index).and_then(|s| s.place)
    }
}

/// A placed bank's shared slots, and the signal that repaints the bank when one changes.
struct Placed {
    slots: std::cell::RefCell<CellSlots>,
    changed: Cell<bool>,
    waker: Cell<Option<std::task::Waker>>,
}

impl Placed {
    fn signal(&self) {
        self.changed.set(true);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// A cell element's state: held while the host keeps drawing the cell, and dropped by GPUI
/// with the element state once it stops, which hides the cell.
struct CellLease {
    placed: Rc<Placed>,
    index: usize,
    lease: u64,
}

impl Drop for CellLease {
    fn drop(&mut self) {
        let hidden = self
            .placed
            .slots
            .try_borrow_mut()
            .is_ok_and(|mut slots| slots.release(self.index, self.lease));
        if hidden {
            self.placed.signal();
        }
    }
}

/// A placed bank's cells ([`MeterBank::cells`]): cheap to clone, kept by the host and used in
/// its renders without reading the bank (so a bank repaint never renders the host).
#[derive(Clone)]
pub struct MeterCells {
    placed: Rc<Placed>,
    options: Rc<MeterOptions>,
    width: f32,
    count: usize,
    owner: WeakEntity<MeterBank>,
}

impl MeterCells {
    /// Meter `index`'s cell: an element the host places anywhere. It takes the meter's size
    /// (its thickness across, `MeterOptions::length` along, or the parent's length when
    /// filling) and paints nothing itself; the bank paints the meter there. A click in its
    /// clip area resets that meter's latch. Draw each cell in one place at a time.
    pub fn cell(&self, index: usize) -> MeterBankCell {
        MeterBankCell {
            cells: self.clone(),
            index,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Cell `index`'s element id, scoped to its bank so two banks' cells never share a slot
/// under one parent. Packed without allocating: a tag, the bank's entity id, the index.
fn cell_element_id(bank: EntityId, index: usize) -> [u8; 20] {
    let mut id = [0; 20];
    id[..4].copy_from_slice(b"mcel");
    id[4..12].copy_from_slice(&bank.as_u64().to_le_bytes());
    id[12..].copy_from_slice(&(index as u64).to_le_bytes());
    id
}

/// One placed meter of a [`MeterBank`] (see [`MeterCells::cell`]).
pub struct MeterBankCell {
    cells: MeterCells,
    index: usize,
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
        Some(ElementId::OpaqueId(cell_element_id(
            self.cells.owner.entity_id(),
            self.index,
        )))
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
        if self.index >= self.cells.count {
            return None;
        }
        let place = CellPlace {
            bounds,
            mask: window.content_mask().bounds,
        };
        let placed = &self.cells.placed;
        let index = self.index;
        let changed = window.with_element_state(global_id, |lease: Option<CellLease>, _| {
            let lease = match lease {
                Some(lease) if lease.index == index && Rc::ptr_eq(&lease.placed, placed) => lease,
                other => {
                    // Another bank's cell drawn at this element path last frame: release it
                    // before leasing this one.
                    drop(other);
                    let lease = placed.slots.borrow_mut().lease();
                    CellLease {
                        placed: placed.clone(),
                        index,
                        lease,
                    }
                }
            };
            let changed = placed.slots.borrow_mut().record(index, lease.lease, place);
            (changed, lease)
        });
        if changed {
            placed.signal();
        }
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
        // A click in the clip area resets this meter, through the bank.
        let owner = self.cells.owner.clone();
        let index = self.index;
        let orientation = self.cells.options.orientation;
        window.on_mouse_event(move |e: &gpui_kit::MouseDownEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !hitbox.is_hovered(window)
            {
                return;
            }
            if cell_clip_hit(bounds, (e.position.x, e.position.y), orientation) {
                MeterBank::route_reset(&owner, index, window, cx);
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
        for scheme in [Scheme::Light, Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let options = MeterOptions::default();
            let well = super::meter_well(&theme, &options);
            assert_eq!(
                well,
                theme.surfaces().sunken,
                "the default well is the sunken surface"
            );
            for zone in &options.zones {
                let ink = super::zone_color(&theme, zone, well);
                assert!(
                    ink.contrast(well) >= super::METER_INK_CONTRAST,
                    "{scheme:?} {:?}: {:.2}:1",
                    zone.color,
                    ink.contrast(well)
                );
            }
            let clip = super::zone_color(
                &theme,
                &MeterZone::new(f32::INFINITY, options.clip_color),
                well,
            );
            assert!(
                clip.contrast(well) >= super::METER_INK_CONTRAST,
                "{scheme:?} clip"
            );
        }
    }

    #[test]
    fn explicit_zone_shades_and_colours_are_used_as_given() {
        let theme = GuiraffeTheme::default();
        let well = Rgb::WHITE;
        let shaded = MeterZone::new(0.0, ColorName::Green).shades(8, 4);
        assert_eq!(
            super::zone_color(&theme, &shaded, well),
            ColorName::Green.shade(8)
        );
        let dark = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        assert_eq!(
            super::zone_color(&dark, &shaded, well),
            ColorName::Green.shade(4)
        );
        let exact = MeterZone::new(0.0, ColorName::Green).rgb(Rgb::hex(0x123456));
        assert_eq!(super::zone_color(&dark, &exact, well), Rgb::hex(0x123456));
        let custom = MeterOptions {
            well: Some(Rgb::BLACK),
            ..Default::default()
        };
        assert_eq!(super::meter_well(&theme, &custom), Rgb::BLACK);
    }

    use super::*;

    fn b() -> Ballistics {
        Ballistics::default()
    }

    #[test]
    fn the_peak_falls_at_its_rate_and_rises_at_once() {
        let s = ChannelState::default().advance(Level::new(-6.0, -12.0), 0.0, &b());
        assert_eq!(s.peak_at(0.0, &b()), -6.0);
        assert_eq!(s.peak_at(0.5, &b()), -18.0, "24 dB/s");
        let s = s.advance(Level::new(-20.0, -30.0), 0.5, &b());
        assert_eq!(
            s.peak_at(0.5, &b()),
            -18.0,
            "a lower input doesn't pull it down"
        );
        let s = s.advance(Level::new(-3.0, -10.0), 0.6, &b());
        assert_eq!(s.peak_at(0.6, &b()), -3.0);
        assert_eq!(s.rms, -10.0, "rms follows the input");
    }

    #[test]
    fn hold_stays_then_falls() {
        let s = ChannelState::default().advance(Level::new(-6.0, -12.0), 0.0, &b());
        assert_eq!(s.hold_at(1.0, &b()), -6.0, "held for 1.5 s");
        assert_eq!(s.hold_at(2.5, &b()), -18.0, "then 12 dB/s");
        let s = s.advance(Level::new(-30.0, -40.0), 2.0, &b());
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
                    s = s.advance(input(t), t, &b());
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
        let mut s = ChannelState::default().advance(Level::new(0.5, -3.0), 0.0, &b());
        assert!(s.clipped);
        s = s.advance(Level::new(-30.0, -40.0), 5.0, &b());
        assert!(s.clipped, "latched");
        s.reset_clip();
        assert!(!s.clipped);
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

    fn place(x: f32, y: f32) -> CellPlace {
        let bounds = Bounds::new(point(px(x), px(y)), size(px(22.), px(80.)));
        CellPlace {
            bounds,
            mask: bounds,
        }
    }

    #[test]
    fn cell_ids_are_scoped_per_bank() {
        let (a, b) = (EntityId::from(1u64), EntityId::from(2u64));
        assert_ne!(cell_element_id(a, 0), cell_element_id(b, 0));
        assert_ne!(cell_element_id(a, 0), cell_element_id(a, 1));
        assert_eq!(cell_element_id(a, 3), cell_element_id(a, 3));
    }

    #[test]
    fn cell_slots_record_places_and_drop_released_cells() {
        let mut slots = CellSlots::new(3);
        let a = slots.lease();
        assert!(slots.record(0, a, place(10., 10.)), "first drawn");
        assert!(!slots.record(0, a, place(10., 10.)), "drawn again in place");
        assert!(slots.record(0, a, place(14., 10.)), "moved");
        assert_eq!(slots.place(0), Some(place(14., 10.)));
        assert!(
            !slots.record(7, a, place(0., 0.)),
            "out of range is ignored"
        );
        assert!(slots.place(1).is_none(), "never drawn");
        // Drawn somewhere else under a new lease: the old one's release changes nothing.
        let b = slots.lease();
        assert_ne!(a, b);
        assert!(slots.record(0, b, place(60., 10.)));
        assert!(!slots.release(0, a));
        assert_eq!(slots.place(0), Some(place(60., 10.)));
        assert!(slots.release(0, b), "the cell is gone");
        assert!(slots.place(0).is_none());
        assert!(!slots.release(0, b), "released once");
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

    #[test]
    fn scale_marks_use_the_bars_unit_mapping() {
        let o = MeterOptions {
            ticks: vec![0.0, -6.0, -27.0, f32::NAN, -90.0],
            ..MeterOptions::default()
        };
        let marks = scale_marks(&o);
        let labels: Vec<&str> = marks.iter().map(|m| m.label.as_ref()).collect();
        assert_eq!(
            labels,
            ["0", "-6", "-27", "-90"],
            "non-finite ticks are skipped"
        );
        for m in &marks {
            assert_eq!(m.unit, o.unit(m.db));
        }
        assert!((marks[2].unit - 0.5).abs() < 1e-6);
        assert_eq!(marks[3].unit, 0.0, "below the floor clamps to it");
        assert!(
            scale_marks(&MeterOptions {
                ticks: Vec::new(),
                ..o
            })
            .is_empty()
        );
    }

    #[test]
    fn scale_labels_are_whole_db_without_a_signed_zero() {
        assert_eq!(scale_label(0.0).as_ref(), "0");
        assert_eq!(scale_label(-0.3).as_ref(), "0");
        assert_eq!(scale_label(-12.0).as_ref(), "-12");
        assert_eq!(scale_label(-5.6).as_ref(), "-6");
        assert_eq!(scale_label(6.0).as_ref(), "6");
    }
}
