//! LevelBar: the general progress or level bar (#253). A meter is a level bar; so is a
//! download's progress, a CPU load or a gain-reduction readout.
//!
//! The bar shows a [`LevelReading`]: a value filling from one end, an optional secondary
//! value drawn as a narrower solid fill inside it (RMS beside peak), an optional marker
//! (a peak-hold tick, a target) and a latch at the far end (a clip light). Its options
//! ([`LevelBarOptions`]) give the orientation, the range, colour stops ([`LevelZone`]),
//! which end it fills from, and a tick scale ([`LevelScale`]).
//!
//! It is a block in two forms:
//!
//! - [`paint_level_bar`]: paint one bar into bounds. Composite views (a [`MeterBank`]
//!   paints N of them in one view) call it directly.
//! - [`LevelBar`]: a render-only [`PaintView`] painter reading a
//!   [`LiveCell<LevelReading>`], written from any thread (an audio callback, a worker).
//!   A write repaints that bar alone: no layout, no host render.
//!
//! ```ignore
//! let level = LiveCell::new(LevelReading::new(0.0), cx);
//! let bar = LevelBar::new(&level, LevelBarOptions::default(), cx);
//! // in a render:
//! options.sized(paint_view(&bar))
//! // from any thread:
//! level.set(LevelReading::new(0.42));
//! ```
//!
//! [`MeterBank`]: crate::MeterBank

use guiraffe_core::{
    ColorName, GuiraffeTheme, Orientation, Rgb, Scheme,
    live::{LiveCell, LivePublisher, LiveValue},
    readable_shade,
};
use guiraffe_gpui::{
    App, Bounds, Context, Entity, Hsla, IntoElement, ParentElement, Pixels, Render, SharedString,
    Styled, Window, div, point, prelude::*, px, relative, size,
};
use guiraffe_layout::{PaintView, Painter};
use std::rc::Rc;

/// The minimum contrast of a bar's ink on its well (WCAG 1.4.11, non-text indicators).
pub const LEVEL_INK_CONTRAST: f32 = 3.0;

/// The most colour stops a bar draws (later ones are ignored).
pub const MAX_ZONES: usize = 7;

/// A colour stop of a bar: values below `below` use `color` (a theme color name).
///
/// By default the zone paints the shade of `color` nearest the theme's filled shade that
/// clears 3:1 on the bar's well (WCAG 1.4.11). `shade_light`/`shade_dark` pick exact shades
/// per scheme, and `rgb` an exact colour; both are used as given.
///
/// Yellow has no shade that clears 3:1 on a light well (its darkest is 2.3:1 on gray 3), so
/// a meter's default middle zone is orange; a yellow zone in the light scheme stays below
/// 3:1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelZone {
    /// The zone's upper end, in the bar's value units.
    pub below: f32,
    pub color: ColorName,
    pub shade_light: Option<u8>,
    pub shade_dark: Option<u8>,
    pub rgb: Option<Rgb>,
}

impl LevelZone {
    pub const fn new(below: f32, color: ColorName) -> Self {
        Self {
            below,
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

/// Which side of its bars a [`LevelScale`] sits on: left or right of vertical bars, above
/// or below horizontal ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleSide {
    /// Left (vertical) or above (horizontal).
    #[default]
    Start,
    /// Right (vertical) or below (horizontal).
    End,
}

/// Everything about a level bar except its reading.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelBarOptions {
    pub orientation: Orientation,
    /// The value at the empty end.
    pub min: f32,
    /// The value at the full end.
    pub max: f32,
    /// Fill from the far end (the top of a vertical bar, the right of a horizontal one):
    /// a gain-reduction meter.
    pub from_end: bool,
    /// Colour stops from `min` up ([`MAX_ZONES`] at most); values at or above the last
    /// stop, or every value without stops, use `color`.
    pub zones: Vec<LevelZone>,
    pub color: ColorName,
    /// The opacity of the value's fill. A meter draws its peak translucent (0.45) and the
    /// secondary value solid over it.
    pub value_alpha: f32,
    /// How far the secondary fill is inset across the bar from each edge, as a fraction of
    /// its thickness (0.2: the middle 60%).
    pub secondary_inset: f32,
    /// The marker's thickness along the bar, in pixels.
    pub marker_px: f32,
    /// The latch's depth at the far end, in pixels.
    pub latch_px: f32,
    /// The track behind the fill; `None` uses the theme's sunken surface.
    pub well: Option<Rgb>,
    /// The opacity of the track.
    pub track_alpha: f32,
    /// Values marked on a [`LevelScale`] beside the bar (empty: no scale).
    pub ticks: Vec<f32>,
    /// Bar thickness across and length along, in pixels.
    pub thickness: f32,
    pub length: f32,
    /// Fill the parent along the bar instead of `length`.
    pub fill: bool,
}

impl Default for LevelBarOptions {
    fn default() -> Self {
        Self {
            orientation: Orientation::Horizontal,
            min: 0.0,
            max: 1.0,
            from_end: false,
            zones: Vec::new(),
            color: ColorName::Blue,
            value_alpha: 1.0,
            secondary_inset: 0.2,
            marker_px: 2.0,
            latch_px: 4.0,
            well: None,
            track_alpha: 1.0,
            ticks: Vec::new(),
            thickness: 8.0,
            length: 160.0,
            fill: false,
        }
    }
}

impl LevelBarOptions {
    pub fn vertical(mut self) -> Self {
        self.orientation = Orientation::Vertical;
        self
    }

    /// The values at the empty and the full end.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn zones(mut self, zones: Vec<LevelZone>) -> Self {
        self.zones = zones;
        self
    }

    pub fn color(mut self, color: ColorName) -> Self {
        self.color = color;
        self
    }

    /// Fill from the far end (see [`LevelBarOptions::from_end`]).
    pub fn from_end(mut self) -> Self {
        self.from_end = true;
        self
    }

    /// Fill the parent along the bar.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn ticks(mut self, ticks: Vec<f32>) -> Self {
        self.ticks = ticks;
        self
    }

    /// `value` as a fraction of the range, clamped to `0..=1`. `+inf` is full; `-inf` and
    /// NaN are empty.
    pub fn unit(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return if value > 0.0 { 1.0 } else { 0.0 };
        }
        let span = self.max - self.min;
        if span == 0.0 || !span.is_finite() {
            return if value >= self.max { 1.0 } else { 0.0 };
        }
        ((value - self.min) / span).clamp(0.0, 1.0)
    }

    /// The colour name of the zone `value` falls in.
    pub fn zone(&self, value: f32) -> ColorName {
        self.zones
            .iter()
            .take(MAX_ZONES)
            .find(|z| value < z.below)
            .map_or(self.color, |z| z.color)
    }

    /// Sizes an element as the bar: `thickness` across and `length` (or the parent's
    /// length when filling) along.
    pub fn sized<T: Styled>(&self, el: T) -> T {
        let vertical = self.orientation == Orientation::Vertical;
        let el = if vertical {
            el.w(px(self.thickness))
        } else {
            el.h(px(self.thickness))
        };
        along(el, self.orientation, self.fill, self.length)
    }
}

/// Size `d` along a bar: the fixed `length`, or the parent's when filling.
pub(crate) fn along<T: Styled>(d: T, orientation: Orientation, fill: bool, length: f32) -> T {
    match (fill, orientation == Orientation::Vertical) {
        (false, true) => d.h(px(length)),
        (false, false) => d.w(px(length)),
        (true, true) => d.h_full(),
        (true, false) => d.w_full(),
    }
}

/// What a bar shows, in its value units. A [`LiveValue`] (two words), so a
/// [`LiveCell<LevelReading>`] feeds a [`LevelBar`] from any thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelReading {
    /// The value filling the bar.
    pub value: f32,
    /// A second value drawn solid and narrower inside the fill (RMS beside peak).
    pub secondary: Option<f32>,
    /// A tick at this value (a peak hold, a target).
    pub marker: Option<f32>,
    /// Light the latch at the far end (a clip indicator).
    pub latched: bool,
}

impl Default for LevelReading {
    fn default() -> Self {
        Self::new(f32::NEG_INFINITY)
    }
}

impl LevelReading {
    /// Just a value.
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            secondary: None,
            marker: None,
            latched: false,
        }
    }
    pub const fn secondary(mut self, value: f32) -> Self {
        self.secondary = Some(value);
        self
    }
    pub const fn marker(mut self, value: f32) -> Self {
        self.marker = Some(value);
        self
    }
    pub const fn latched(mut self, latched: bool) -> Self {
        self.latched = latched;
        self
    }
}

const HAS_SECONDARY: u64 = 1 << 32;
const HAS_MARKER: u64 = 1 << 33;
const LATCHED: u64 = 1 << 34;

impl LiveValue for LevelReading {
    const WORDS: usize = 2;
    fn encode(self, out: &mut [u64]) {
        let secondary = self.secondary.unwrap_or(0.0);
        if let Some(w) = out.first_mut() {
            *w = u64::from(self.value.to_bits()) | u64::from(secondary.to_bits()) << 32;
        }
        if let Some(w) = out.get_mut(1) {
            let mut flags = 0;
            if self.secondary.is_some() {
                flags |= HAS_SECONDARY;
            }
            if self.marker.is_some() {
                flags |= HAS_MARKER;
            }
            if self.latched {
                flags |= LATCHED;
            }
            *w = u64::from(self.marker.unwrap_or(0.0).to_bits()) | flags;
        }
    }
    fn decode(words: &[u64]) -> Self {
        let a = words.first().copied().unwrap_or(0);
        let b = words.get(1).copied().unwrap_or(0);
        Self {
            value: f32::from_bits(a as u32),
            secondary: (b & HAS_SECONDARY != 0).then(|| f32::from_bits((a >> 32) as u32)),
            marker: (b & HAS_MARKER != 0).then(|| f32::from_bits(b as u32)),
            latched: b & LATCHED != 0,
        }
    }
}

/// A bar's colours resolved for a theme: computed once per theme, copied into paint (no
/// allocation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelColors {
    /// `(below, colour)` per stop; unused slots are `(+inf, color)`.
    pub zones: [(f32, Hsla); MAX_ZONES + 1],
    /// Values at or above the last stop.
    pub color: Hsla,
    pub well: Hsla,
}

impl LevelColors {
    pub fn resolve(theme: &GuiraffeTheme, options: &LevelBarOptions) -> Self {
        let well = level_well(theme, options);
        let color = readable(theme, options.color, well).to_hsla();
        let mut zones = [(f32::INFINITY, color); MAX_ZONES + 1];
        for (slot, z) in zones.iter_mut().zip(options.zones.iter().take(MAX_ZONES)) {
            *slot = (z.below, zone_color(theme, z, well).to_hsla());
        }
        Self {
            zones,
            color,
            well: well.to_hsla(),
        }
    }

    /// The colour of `value`'s zone.
    pub fn at(&self, value: f32) -> Hsla {
        self.zones
            .iter()
            .find(|(below, _)| value < *below)
            .map_or(self.color, |z| z.1)
    }
}

/// The bar's well: `LevelBarOptions::well`, else the theme's sunken surface.
pub fn level_well(theme: &GuiraffeTheme, options: &LevelBarOptions) -> Rgb {
    options.well.unwrap_or_else(|| theme.surfaces().sunken)
}

/// The colour a zone paints on `well` (see [`LevelZone`]).
pub fn zone_color(theme: &GuiraffeTheme, zone: &LevelZone, well: Rgb) -> Rgb {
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
    readable_shade(color, preferred, well, LEVEL_INK_CONTRAST)
}

/// A rectangle of a bar, as fractions: `along` from the fill's origin (`0`) to the far end
/// (`1`), `across` from one edge (`0`) to the other (`1`). Pure.
pub fn bar_rect(
    bounds: Bounds<Pixels>,
    orientation: Orientation,
    from_end: bool,
    (a, b): (f32, f32),
    (c0, c1): (f32, f32),
) -> Option<Bounds<Pixels>> {
    if b <= a {
        return None;
    }
    // Fractions from the bar's start (bottom / left).
    let (a, b) = if from_end { (1.0 - b, 1.0 - a) } else { (a, b) };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (x, y, rw, rh) = match orientation {
        Orientation::Vertical => (w * c0, h - b * h, w * (c1 - c0), (b - a) * h),
        Orientation::Horizontal => (a * w, h * c0, (b - a) * w, h * (c1 - c0)),
    };
    Some(Bounds::new(
        bounds.origin + point(px(x), px(y)),
        size(px(rw.max(0.0)), px(rh.max(0.0))),
    ))
}

/// Paints one bar showing `reading` into `bounds`: the track, the value's zone bands, the
/// secondary value, the marker and the latch. Allocates nothing.
pub fn paint_level_bar(
    bounds: Bounds<Pixels>,
    options: &LevelBarOptions,
    colors: &LevelColors,
    reading: LevelReading,
    window: &mut Window,
) {
    let o = options;
    let length = f32::from(match o.orientation {
        Orientation::Vertical => bounds.size.height,
        Orientation::Horizontal => bounds.size.width,
    })
    .max(1.0);
    let rect = |along: (f32, f32), across: (f32, f32), color: Hsla, window: &mut Window| {
        if let Some(r) = bar_rect(bounds, o.orientation, o.from_end, along, across) {
            window.paint_quad(guiraffe_gpui::fill(r, color));
        }
    };
    let mut track = colors.well;
    track.a *= o.track_alpha;
    rect((0.0, 1.0), (0.0, 1.0), track, window);
    let value = o.unit(reading.value);
    let secondary = reading.secondary.map(|v| o.unit(v));
    let inset = o.secondary_inset.clamp(0.0, 0.5);
    // Each zone band up to the value (translucent if asked) and to the secondary value.
    let mut from = 0.0;
    let stops = colors.zones.iter().map(|z| (o.unit(z.0.min(o.max)), z.1));
    for (to, color) in stops.chain(std::iter::once((1.0, colors.color))) {
        let mut tint = color;
        tint.a *= o.value_alpha;
        rect((from, to.min(value)), (0.0, 1.0), tint, window);
        if let Some(s) = secondary {
            rect((from, to.min(s)), (inset, 1.0 - inset), color, window);
        }
        from = to;
        if to >= 1.0 {
            break;
        }
    }
    if let Some(marker) = reading.marker {
        let at = o.unit(marker);
        if at > 0.0 {
            let tick = o.marker_px / length;
            rect(
                ((at - tick).max(0.0), at),
                (0.0, 1.0),
                colors.at(marker),
                window,
            );
        }
    }
    if reading.latched {
        let latch = o.latch_px / length;
        rect((1.0 - latch, 1.0), (0.0, 1.0), colors.color, window);
    }
}

/// A level bar fed by a [`LiveCell<LevelReading>`]: the [`Painter`] of a render-only
/// [`PaintView`]. A write to the cell, from any thread, repaints this bar alone.
pub struct LevelBar {
    cell: LiveCell<LevelReading>,
    options: LevelBarOptions,
    colors: Option<(GuiraffeTheme, LevelColors)>,
}

impl LevelBar {
    /// A bar showing `cell` with `options`; place it with
    /// [`paint_view`](guiraffe_layout::paint_view), sized by [`LevelBarOptions::sized`].
    pub fn new(
        cell: &LiveCell<LevelReading>,
        options: LevelBarOptions,
        cx: &mut App,
    ) -> Entity<PaintView<Self>> {
        let view = PaintView::new(
            Self {
                cell: cell.clone(),
                options,
                colors: None,
            },
            cx,
        );
        cell.watch(view.entity_id(), cx);
        view
    }

    /// The cell it shows.
    pub fn cell(&self) -> &LiveCell<LevelReading> {
        &self.cell
    }

    pub fn options(&self) -> &LevelBarOptions {
        &self.options
    }

    /// Changes the options (through [`PaintView::update`], which repaints the bar).
    pub fn set_options(&mut self, options: LevelBarOptions) {
        if options != self.options {
            self.options = options;
            self.colors = None;
        }
    }
}

impl Painter for LevelBar {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        LivePublisher::ensure_attached(window, cx);
        let theme = GuiraffeTheme::global(cx);
        let colors = match &self.colors {
            Some((seen, colors)) if seen == theme => *colors,
            _ => {
                let colors = LevelColors::resolve(theme, &self.options);
                self.colors = Some((theme.clone(), colors));
                colors
            }
        };
        paint_level_bar(bounds, &self.options, &colors, self.cell.get(), window);
    }
}

// ---------------------------------------------------------------------------
// Scale

/// One label of a bar's scale: where it sits along the bar and what it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleMark {
    /// The tick's value.
    pub value: f32,
    /// Its place along the bar, as [`LevelBarOptions::unit`] maps it.
    pub unit: f32,
    pub label: SharedString,
}

/// The scale labels for `options.ticks`, with the same unit mapping as the bars. Pure; built
/// once, not per frame. Non-finite ticks are skipped.
pub fn scale_marks(options: &LevelBarOptions) -> Vec<ScaleMark> {
    options
        .ticks
        .iter()
        .filter(|t| t.is_finite())
        .map(|&value| ScaleMark {
            value,
            unit: options.unit(value),
            label: scale_label(value),
        })
        .collect()
}

/// A tick's label: a whole number, `0` without a sign.
pub fn scale_label(value: f32) -> SharedString {
    let rounded = value.round();
    if rounded == 0.0 {
        SharedString::new_static("0")
    } else {
        format!("{rounded:.0}").into()
    }
}

/// The scale column beside bars drawn with `o`: labels placed along the bar by fraction, so
/// a filling bar's scale follows its size. The column is filled along its length, so a bar
/// from its far end reads its scale the same way.
fn scale_column(o: &LevelBarOptions, color: Hsla, marks: &[ScaleMark]) -> guiraffe_gpui::Div {
    let vertical = o.orientation == Orientation::Vertical;
    let from_end = o.from_end;
    div()
        .relative()
        .flex_none()
        .when(vertical, |d| d.w(px(22.)))
        .when(!vertical, |d| d.h(px(12.)))
        .map(|d| along(d, o.orientation, o.fill, o.length))
        .text_size(px(9.))
        .text_color(color)
        .children(marks.iter().map(|m| {
            let at = if from_end { 1.0 - m.unit } else { m.unit };
            div()
                .absolute()
                .when(vertical, |d| {
                    d.left(px(3.)).top(relative(1.0 - at)).mt(px(-6.))
                })
                .when(!vertical, |d| d.top_0().left(relative(at)).ml(px(-6.)))
                .child(m.label.clone())
        }))
}

/// A scale column for bars drawn with one [`LevelBarOptions`] (the #227 shared scale): the
/// labels of `options.ticks`, placed with the bars' unit mapping along their length (fixed
/// or filling). Its own view: it renders when created or when the theme changes, never when
/// values change, so it costs nothing per frame.
pub struct LevelScale {
    options: Rc<LevelBarOptions>,
    marks: Vec<ScaleMark>,
    renders: usize,
}

impl LevelScale {
    pub fn new(options: LevelBarOptions, cx: &mut App) -> Entity<Self> {
        Self::shared(Rc::new(options), cx)
    }

    pub(crate) fn shared(options: Rc<LevelBarOptions>, cx: &mut App) -> Entity<Self> {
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

    /// How many times the scale has rendered (a gate: values changing must not render it).
    #[doc(hidden)]
    pub fn render_count(&self) -> usize {
        self.renders
    }
}

impl Render for LevelScale {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let dim = GuiraffeTheme::global(cx).surfaces().dimmed.to_hsla();
        scale_column(&self.options, dim, &self.marks).debug_selector(|| "level-scale".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_clamp_and_handle_infinities() {
        let o = LevelBarOptions::default().range(-60.0, 6.0);
        assert_eq!(o.unit(-60.0), 0.0);
        assert_eq!(o.unit(6.0), 1.0);
        assert_eq!(o.unit(f32::NEG_INFINITY), 0.0);
        assert_eq!(o.unit(f32::INFINITY), 1.0);
        assert_eq!(o.unit(f32::NAN), 0.0);
        assert!((o.unit(-27.0) - 0.5).abs() < 1e-6);
        let flat = LevelBarOptions::default().range(1.0, 1.0);
        assert_eq!(
            flat.unit(0.5),
            0.0,
            "an empty range does not divide by zero"
        );
        assert_eq!(flat.unit(1.0), 1.0);
    }

    #[test]
    fn zones_pick_the_first_stop_above() {
        let o = LevelBarOptions::default()
            .zones(vec![
                LevelZone::new(-6.0, ColorName::Green),
                LevelZone::new(0.0, ColorName::Orange),
            ])
            .color(ColorName::Red);
        assert_eq!(o.zone(-20.0), ColorName::Green);
        assert_eq!(o.zone(-3.0), ColorName::Orange);
        assert_eq!(o.zone(0.0), ColorName::Red, "at the last stop");
        assert_eq!(LevelBarOptions::default().zone(0.5), ColorName::Blue);
    }

    #[test]
    fn a_reading_round_trips_through_its_words() {
        let readings = [
            LevelReading::new(0.25),
            LevelReading::new(-6.0)
                .secondary(-12.0)
                .marker(-3.0)
                .latched(true),
            LevelReading::new(f32::NEG_INFINITY).marker(0.0),
            LevelReading::default().secondary(f32::NEG_INFINITY),
        ];
        for r in readings {
            let mut words = [0u64; 2];
            r.encode(&mut words);
            assert_eq!(LevelReading::decode(&words), r);
        }
    }

    #[test]
    fn rects_fill_from_the_start_or_the_far_end() {
        let b = Bounds::new(point(px(10.), px(20.)), size(px(10.), px(100.)));
        let r = bar_rect(b, Orientation::Vertical, false, (0.0, 0.25), (0.0, 1.0));
        assert_eq!(
            r,
            Some(Bounds::new(point(px(10.), px(95.)), size(px(10.), px(25.)))),
            "vertical fills from the bottom"
        );
        let r = bar_rect(b, Orientation::Vertical, true, (0.0, 0.25), (0.2, 0.8));
        assert_eq!(
            r,
            Some(Bounds::new(point(px(12.), px(20.)), size(px(6.), px(25.)))),
            "from the end: from the top, inset across"
        );
        let w = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(8.)));
        let r = bar_rect(w, Orientation::Horizontal, true, (0.0, 0.5), (0.0, 1.0));
        assert_eq!(
            r,
            Some(Bounds::new(point(px(100.), px(0.)), size(px(100.), px(8.)))),
            "horizontal from the end: from the right"
        );
        assert_eq!(
            bar_rect(w, Orientation::Horizontal, false, (0.5, 0.5), (0.0, 1.0)),
            None,
            "empty"
        );
    }

    #[test]
    fn colours_follow_the_zones_and_clear_3_to_1_by_default() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let o = LevelBarOptions::default()
                .zones(vec![LevelZone::new(0.5, ColorName::Green)])
                .color(ColorName::Red);
            let c = LevelColors::resolve(&theme, &o);
            let well = level_well(&theme, &o);
            assert_eq!(c.well, well.to_hsla());
            assert_eq!(c.at(0.2), zone_color(&theme, &o.zones[0], well).to_hsla());
            assert_eq!(c.at(0.7), c.color);
            assert!(readable(&theme, ColorName::Red, well).contrast(well) >= LEVEL_INK_CONTRAST);
        }
    }

    #[test]
    fn explicit_zone_shades_and_colours_are_used_as_given() {
        let theme = GuiraffeTheme::default();
        let well = Rgb::WHITE;
        let shaded = LevelZone::new(0.0, ColorName::Green).shades(8, 4);
        assert_eq!(zone_color(&theme, &shaded, well), ColorName::Green.shade(8));
        let dark = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        assert_eq!(zone_color(&dark, &shaded, well), ColorName::Green.shade(4));
        let exact = LevelZone::new(0.0, ColorName::Green).rgb(Rgb::hex(0x123456));
        assert_eq!(zone_color(&dark, &exact, well), Rgb::hex(0x123456));
        let custom = LevelBarOptions {
            well: Some(Rgb::BLACK),
            ..Default::default()
        };
        assert_eq!(level_well(&theme, &custom), Rgb::BLACK);
    }

    #[test]
    fn scale_marks_use_the_bars_unit_mapping() {
        let o = LevelBarOptions::default().range(-60.0, 6.0).ticks(vec![
            0.0,
            -6.0,
            -27.0,
            f32::NAN,
            -90.0,
        ]);
        let marks = scale_marks(&o);
        let labels: Vec<&str> = marks.iter().map(|m| m.label.as_ref()).collect();
        assert_eq!(
            labels,
            ["0", "-6", "-27", "-90"],
            "non-finite ticks are skipped"
        );
        for m in &marks {
            assert_eq!(m.unit, o.unit(m.value));
        }
        assert_eq!(marks[3].unit, 0.0, "below the floor clamps to it");
    }

    #[test]
    fn scale_labels_are_whole_numbers_without_a_signed_zero() {
        assert_eq!(scale_label(0.0).as_ref(), "0");
        assert_eq!(scale_label(-0.3).as_ref(), "0");
        assert_eq!(scale_label(-12.0).as_ref(), "-12");
        assert_eq!(scale_label(-5.6).as_ref(), "-6");
        assert_eq!(scale_label(6.0).as_ref(), "6");
    }
}
