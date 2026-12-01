//! Wavetable: the frames of a wavetable, stacked back and up in pseudo-3D or laid out as a
//! scrollable strip, with the current (possibly fractional) position highlighted.
//!
//! The host keeps the table in a [`LiveRing`] (frames back to back,
//! [`WavetableOptions::frame_len`] samples each) and writes it with [`LiveRing::replace`] from
//! any one producer thread; the frames view repaints alone, once per frame in which it
//! changed. Each frame is reduced to a min/max band per
//! pixel column once per change ([`WavetableColumns`]); a repaint with an unchanged table reads
//! the cached columns and allocates nothing. Moving the position repaints the frames view
//! alone.
//!
//! ```ignore
//! let table = LiveRing::new(256 * 2048, cx);
//! table.replace(&samples);
//! let view = Wavetable::new(&table, WavetableOptions::default().frame_len(2048), cx);
//! cx.subscribe(&view, |_, event: &WavetableEvent, cx| { /* the host moves its position */ });
//! view.update(cx, |w, cx| w.set_position(12.5, cx));
//! ```
//!
//! A click or a drag picks a frame: [`WavetableEvent::Picked`] on the press and at each new
//! position while dragging, [`WavetableEvent::PickEnded`] on release. The view never moves its
//! own position; the host owns the table, the position and undo. Once registered
//! ([`Wavetable::register`]) the `set_value` bus action picks a position too.

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, EntityId, EventEmitter, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Render,
    ScrollEvent, SharedString, Styled, WeakEntity, Window, div, point, prelude::FluentBuilder, px,
    size,
};
use guiraffe_core::live::{LivePublisher, LiveRing};
use guiraffe_core::{
    FillPaint, GuiraffeTheme, Size, SurfaceKind,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Source, names,
    },
    widget_value::Value,
};
use guiraffe_timeline::{
    plot::Ink,
    scope::{bridge_columns, min_max_columns},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// How the frames are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WavetableLayout {
    /// Every frame over the whole view, each one offset back (right) and up from the one
    /// before: frame 0 at the front, bottom left.
    #[default]
    Stacked,
    /// One cell per frame, left to right, scrolled horizontally.
    Strip,
}

/// How a wavetable view looks and reads its table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavetableOptions {
    /// Samples per frame; the table holds `len / frame_len` whole frames.
    pub frame_len: usize,
    pub layout: WavetableLayout,
    /// Stacked: how far the last frame sits from the first, as fractions of the width (right)
    /// and the height (up).
    pub depth: (f32, f32),
    /// Stacked: at most this many frames are drawn, evenly spaced through the table; the
    /// highlighted position is always drawn.
    pub max_stacked: usize,
    /// Strip: the width of one frame's cell, in pixels.
    pub cell_width: f32,
    /// The values at the bottom and top of a frame; samples outside are clamped.
    pub range: (f32, f32),
    /// Picks land on whole frames (on by default). Off: picks are fractional positions.
    pub snap: bool,
    /// The highlighted frame's ink (the theme's primary colour by default).
    pub ink: Ink,
    /// The surface the view sits on: its well, and what inks are resolved against.
    pub surface: SurfaceKind,
    /// Paint the well (on by default).
    pub background: bool,
}

impl Default for WavetableOptions {
    fn default() -> Self {
        Self {
            frame_len: 2048,
            layout: WavetableLayout::Stacked,
            depth: (0.25, 0.5),
            max_stacked: 64,
            cell_width: 96.0,
            range: (-1.0, 1.0),
            snap: true,
            ink: Ink::Accent,
            surface: SurfaceKind::Sunken,
            background: true,
        }
    }
}

impl WavetableOptions {
    pub fn frame_len(mut self, samples: usize) -> Self {
        self.frame_len = samples;
        self
    }
    pub fn layout(mut self, layout: WavetableLayout) -> Self {
        self.layout = layout;
        self
    }
    pub fn depth(mut self, x: f32, y: f32) -> Self {
        self.depth = (x, y);
        self
    }
    pub fn max_stacked(mut self, frames: usize) -> Self {
        self.max_stacked = frames;
        self
    }
    pub fn cell_width(mut self, width: f32) -> Self {
        self.cell_width = width;
        self
    }
    pub fn range(mut self, lo: f32, hi: f32) -> Self {
        self.range = (lo, hi);
        self
    }
    pub fn snap(mut self, snap: bool) -> Self {
        self.snap = snap;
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

    /// The options with bad values clamped: a frame of at least 1 sample, depths in `0..=0.9`,
    /// at least 2 stacked frames, cells at least 4 pixels wide, a non-empty range.
    pub fn sanitized(mut self) -> Self {
        let (lo, hi) = self.range;
        let valid = lo.is_finite() && hi.is_finite() && hi > lo;
        debug_assert!(
            valid && self.frame_len > 0 && self.cell_width.is_finite(),
            "bad wavetable options: {self:?}"
        );
        if !valid {
            self.range = (-1.0, 1.0);
        }
        self.frame_len = self.frame_len.max(1);
        let depth = |d: f32| {
            if d.is_finite() {
                d.clamp(0.0, 0.9)
            } else {
                0.0
            }
        };
        self.depth = (depth(self.depth.0), depth(self.depth.1));
        self.max_stacked = self.max_stacked.max(2);
        self.cell_width = if self.cell_width.is_finite() {
            self.cell_width.max(4.0)
        } else {
            96.0
        };
        self
    }

    /// The `y` of `value` in a frame `height` tall, from its top.
    pub fn value_y(&self, value: f32, height: f32) -> f32 {
        let (lo, hi) = self.range;
        let t = ((hi - value) / (hi - lo)).clamp(0.0, 1.0);
        let t = if t.is_nan() { 0.5 } else { t };
        t * height
    }
}

/// A frame's box within the view, in pixels from the view's top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where the frames of a table of `frames` frames sit in a view `width × height`: pure layout
/// and hit testing, shared by painting and the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavetableGeometry {
    pub frames: usize,
    pub width: f32,
    pub height: f32,
    pub options: WavetableOptions,
    /// Strip: pixels scrolled from the first cell.
    pub scroll: f32,
}

/// Horizontal padding inside a strip cell, each side.
const CELL_INSET: f32 = 2.0;

impl WavetableGeometry {
    pub fn new(frames: usize, width: f32, height: f32, options: WavetableOptions) -> Self {
        Self {
            frames,
            width: width.max(0.0),
            height: height.max(0.0),
            options: options.sanitized(),
            scroll: 0.0,
        }
    }

    /// With the strip scrolled `scroll` pixels (clamped to [`Self::max_scroll`]).
    pub fn scrolled(mut self, scroll: f32) -> Self {
        self.scroll = if scroll.is_finite() {
            scroll.clamp(0.0, self.max_scroll())
        } else {
            0.0
        };
        self
    }

    /// The last position, `frames - 1` (0 for an empty table).
    pub fn last(&self) -> f32 {
        self.frames.saturating_sub(1) as f32
    }

    /// `position` clamped to the table, and rounded to a frame when the options snap.
    pub fn clamp_position(&self, position: f32) -> f32 {
        let p = if position.is_finite() { position } else { 0.0 };
        let p = p.clamp(0.0, self.last());
        if self.options.snap { p.round() } else { p }
    }

    /// The strip's furthest scroll: its cells' total width past the view.
    pub fn max_scroll(&self) -> f32 {
        match self.options.layout {
            WavetableLayout::Strip => {
                (self.frames as f32 * self.options.cell_width - self.width).max(0.0)
            }
            WavetableLayout::Stacked => 0.0,
        }
    }

    /// The stacked offsets from the first frame to the last, `(right, up)` in pixels.
    fn depth_px(&self) -> (f32, f32) {
        if self.frames < 2 {
            return (0.0, 0.0);
        }
        (
            (self.options.depth.0 * self.width).round(),
            (self.options.depth.1 * self.height).round(),
        )
    }

    /// Pixel columns of one frame's trace: every frame is decimated to this width.
    pub fn frame_columns(&self) -> usize {
        let w = match self.options.layout {
            WavetableLayout::Stacked => self.width - self.depth_px().0,
            WavetableLayout::Strip => self.options.cell_width - 2.0 * CELL_INSET,
        };
        w.max(0.0).floor() as usize
    }

    /// The box of the frame at `position`, which may be fractional (between two frames).
    pub fn frame_rect(&self, position: f32) -> FrameRect {
        match self.options.layout {
            WavetableLayout::Stacked => {
                let (dx, dy) = self.depth_px();
                let s = if self.frames < 2 {
                    0.0
                } else {
                    (position / self.last()).clamp(0.0, 1.0)
                };
                FrameRect {
                    x: (s * dx).round(),
                    y: (dy * (1.0 - s)).round(),
                    w: self.frame_columns() as f32,
                    h: self.height - dy,
                }
            }
            WavetableLayout::Strip => FrameRect {
                x: (position * self.options.cell_width - self.scroll + CELL_INSET).round(),
                y: CELL_INSET,
                w: self.frame_columns() as f32,
                h: (self.height - 2.0 * CELL_INSET).max(0.0),
            },
        }
    }

    /// The strip cell of frame `frame`: `(x, width)`.
    pub fn cell(&self, frame: usize) -> (f32, f32) {
        let w = self.options.cell_width;
        (frame as f32 * w - self.scroll, w)
    }

    /// The (fractional, unsnapped) position under the point `(x, y)`, clamped to the table;
    /// `None` for an empty table.
    ///
    /// Stacked: the point is projected onto the line through the frames' centres, so moving
    /// up and right walks back through the stack. Strip: the cell under `x`, with its centre
    /// at the whole frame.
    pub fn position_at(&self, x: f32, y: f32) -> Option<f32> {
        if self.frames == 0 || !x.is_finite() || !y.is_finite() {
            return None;
        }
        let last = self.last();
        let p = match self.options.layout {
            WavetableLayout::Stacked => {
                let (dx, dy) = self.depth_px();
                let first = self.frame_rect(0.0);
                let (cx, cy) = (first.x + first.w / 2.0, first.y + first.h / 2.0);
                let len2 = dx * dx + dy * dy;
                if len2 <= f32::EPSILON {
                    // No depth: across the width.
                    if self.width <= 0.0 {
                        0.0
                    } else {
                        x / self.width * last
                    }
                } else {
                    ((x - cx) * dx - (y - cy) * dy) / len2 * last
                }
            }
            WavetableLayout::Strip => (x + self.scroll) / self.options.cell_width - 0.5,
        };
        Some(p.clamp(0.0, last))
    }

    /// The frames to draw, back to front, for a view highlighting `position`: every frame (or
    /// `max_stacked` of them, evenly spaced) stacked, the cells in view in the strip.
    pub fn drawn_frames(&self, mut each: impl FnMut(usize)) {
        if self.frames == 0 {
            return;
        }
        match self.options.layout {
            WavetableLayout::Stacked => {
                let shown = self.frames.min(self.options.max_stacked);
                if shown == self.frames {
                    (0..self.frames).rev().for_each(each);
                } else {
                    let step = self.last() as f64 / (shown - 1) as f64;
                    for k in (0..shown).rev() {
                        each((k as f64 * step).round() as usize);
                    }
                }
            }
            WavetableLayout::Strip => {
                let w = self.options.cell_width;
                let first = (self.scroll / w).floor().max(0.0) as usize;
                let end =
                    (((self.scroll + self.width) / w).ceil().max(0.0) as usize).min(self.frames);
                (first..end).for_each(&mut each);
            }
        }
    }

    /// The strip scroll that brings frame `frame`'s cell into view from `self.scroll`.
    pub fn scroll_to(&self, frame: usize) -> f32 {
        let (x, w) = self.cell(frame);
        let scroll = if x < 0.0 {
            self.scroll + x
        } else if x + w > self.width {
            self.scroll + x + w - self.width
        } else {
            self.scroll
        };
        scroll.clamp(0.0, self.max_scroll())
    }
}

/// The frames `(a, b, t)` either side of a fractional position: the highlight is frame `a`
/// blended `t` of the way to frame `b`.
pub fn blend(position: f32, frames: usize) -> (usize, usize, f32) {
    let last = frames.saturating_sub(1);
    let p = if position.is_finite() {
        position.clamp(0.0, last as f32)
    } else {
        0.0
    };
    let a = (p.floor() as usize).min(last);
    let b = (a + 1).min(last);
    (a, b, if a == b { 0.0 } else { p - a as f32 })
}

/// A table's decimated frames, reused repaint to repaint: rebuilt only when the table's
/// version, the frame length or the column count changes. Allocates only when the table or
/// the width grows.
#[derive(Debug, Default)]
pub struct WavetableColumns {
    samples: Vec<f32>,
    columns: Vec<(f32, f32)>,
    frames: usize,
    width: usize,
    key: Option<((u64, usize), usize, usize)>,
    rebuilds: usize,
}

impl WavetableColumns {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reduce every frame of `table` to `width` columns, unless nothing changed since the
    /// last call. Returns whether it rebuilt.
    pub fn update(&mut self, table: &LiveRing<f32>, frame_len: usize, width: usize) -> bool {
        let capacity = table.capacity();
        self.update_with(
            capacity,
            (table.written(), table.len()),
            |out| table.latest_into(capacity, out),
            frame_len,
            width,
        )
    }

    /// [`WavetableColumns::update`] over any source: `version` changes whenever the table
    /// does, and `read(out)` fills `out` with up to `capacity` samples, oldest first.
    pub fn update_with(
        &mut self,
        capacity: usize,
        version: (u64, usize),
        read: impl FnOnce(&mut Vec<f32>),
        frame_len: usize,
        width: usize,
    ) -> bool {
        let frame_len = frame_len.max(1);
        let key = (version, frame_len, width);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.rebuilds += 1;
        self.samples
            .reserve(capacity.saturating_sub(self.samples.len()));
        read(&mut self.samples);
        let held = self.samples.len().min(capacity);
        self.frames = held / frame_len;
        self.width = width;
        self.columns
            .resize(self.frames * width, (f32::NAN, f32::NAN));
        if width == 0 {
            return true;
        }
        for (frame, out) in self
            .samples
            .chunks_exact(frame_len)
            .zip(self.columns.chunks_exact_mut(width))
        {
            min_max_columns(frame, width, out);
            bridge_columns(out);
        }
        true
    }

    /// Whole frames held as of the last update.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Columns per frame as of the last update.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Times the columns were rebuilt (diagnostics and tests).
    pub fn rebuilds(&self) -> usize {
        self.rebuilds
    }

    /// Frame `frame`'s columns, `(min, max)` each.
    pub fn frame(&self, frame: usize) -> &[(f32, f32)] {
        let w = self.width;
        self.columns
            .get(frame * w..(frame + 1) * w)
            .unwrap_or_default()
    }

    /// Column `c` of the blend of frames `a` and `b`, `t` of the way to `b`.
    pub fn blended(&self, a: usize, b: usize, t: f32, c: usize) -> (f32, f32) {
        let nan = (f32::NAN, f32::NAN);
        let (la, ha) = self.frame(a).get(c).copied().unwrap_or(nan);
        if t == 0.0 {
            return (la, ha);
        }
        let (lb, hb) = self.frame(b).get(c).copied().unwrap_or(nan);
        (la + (lb - la) * t, ha + (hb - ha) * t)
    }
}

/// Each column of a trace as `(column, top, height)` within `rect`, from `column(c)`.
fn trace_runs(
    rect: FrameRect,
    width: usize,
    options: &WavetableOptions,
    column: impl Fn(usize) -> (f32, f32),
    mut emit: impl FnMut(f32, f32, f32),
) {
    for c in 0..width {
        let (lo, hi) = column(c);
        if lo.is_nan() || hi.is_nan() {
            continue;
        }
        let top = options.value_y(hi, rect.h);
        let bottom = options.value_y(lo, rect.h);
        emit(rect.x + c as f32, rect.y + top, (bottom - top).max(1.0));
    }
}

/// Where a pick came from in a gesture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WavetableEvent {
    /// The user picked `position` (fractional unless the options snap; `frame` is the nearest
    /// whole frame): on the press, at each new position while dragging, and from the
    /// `set_value` bus action.
    Picked {
        position: f32,
        frame: usize,
        source: Source,
    },
    /// A pick gesture ended at `position`: the release of a drag, or right after a bus pick.
    /// A host that records undo per gesture commits here.
    PickEnded {
        position: f32,
        frame: usize,
        source: Source,
    },
}

/// What the frames view shares with its control.
struct Shared {
    options: Cell<WavetableOptions>,
    position: Cell<f32>,
    scroll: Cell<f32>,
    /// The frames view's bounds as last painted, for hit testing.
    bounds: Cell<Bounds<Pixels>>,
    renders: Cell<usize>,
}

impl Shared {
    fn geometry(&self, frames: usize) -> WavetableGeometry {
        let b = self.bounds.get();
        WavetableGeometry::new(
            frames,
            f32::from(b.size.width),
            f32::from(b.size.height),
            self.options.get(),
        )
        .scrolled(self.scroll.get())
    }
}

/// The resolved inks: other frames, the highlight, the highlighted strip cell.
#[derive(Clone, Copy)]
struct Inks {
    frames: Hsla,
    highlight: Hsla,
    cell: Hsla,
}

/// The frames: the only part of the view that repaints when the table or position changes.
struct WavetableFrames {
    table: LiveRing<f32>,
    shared: Rc<Shared>,
    columns: Rc<RefCell<WavetableColumns>>,
    inks: Option<(GuiraffeTheme, WavetableOptions, Inks)>,
}

impl Render for WavetableFrames {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        LivePublisher::ensure_attached(window, cx);
        let shared = self.shared.clone();
        shared.renders.set(shared.renders.get() + 1);
        let options = shared.options.get();
        let theme = GuiraffeTheme::global(cx);
        let inks = match &self.inks {
            Some((seen, o, inks))
                if seen == theme && o.ink == options.ink && o.surface == options.surface =>
            {
                *inks
            }
            _ => {
                let well = theme.surfaces().of(options.surface);
                let inks = Inks {
                    frames: Ink::Dimmed.resolve(theme, well).to_hsla(),
                    highlight: options.ink.resolve(theme, well).to_hsla(),
                    cell: Ink::Selection.resolve(theme, well).to_hsla(),
                };
                self.inks = Some((theme.clone(), options, inks));
                inks
            }
        };
        let table = self.table.clone();
        let columns = self.columns.clone();
        FillPaint::new(
            move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
                let Ok(mut columns) = columns.try_borrow_mut() else {
                    return;
                };
                shared.bounds.set(bounds);
                let probe = shared.geometry(table.len() / options.frame_len.max(1));
                columns.update(&table, options.frame_len, probe.frame_columns());
                let g = shared.geometry(columns.frames());
                shared.scroll.set(g.scroll);
                // Clip here rather than with an overflow container: strip cells run past the
                // edges, and a clipping container costs a layer copy per frame on gpui-fast.
                let mask = gpui_kit::ContentMask { bounds };
                window.with_content_mask(Some(mask), |window| {
                    paint_frames(&g, &columns, shared.position.get(), inks, bounds, window);
                });
            },
        )
    }
}

fn paint_frames(
    g: &WavetableGeometry,
    columns: &WavetableColumns,
    position: f32,
    inks: Inks,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    if g.frames == 0 {
        return;
    }
    let origin = bounds.origin;
    let width = columns.width();
    let options = &g.options;
    let mut quad = |x: f32, y: f32, w: f32, h: f32, color: Hsla| {
        window.paint_quad(gpui_kit::fill(
            Bounds::new(
                point(origin.x + px(x), origin.y + px(y)),
                size(px(w), px(h)),
            ),
            color,
        ));
    };
    let (a, b, t) = blend(position, g.frames);
    match options.layout {
        WavetableLayout::Stacked => {
            let last = g.last().max(1.0);
            g.drawn_frames(|frame| {
                // Back frames fade.
                let alpha = 0.85 - 0.6 * frame as f32 / last;
                let color = inks.frames.opacity(alpha);
                let rect = g.frame_rect(frame as f32);
                trace_runs(
                    rect,
                    width,
                    options,
                    |c| {
                        columns
                            .frame(frame)
                            .get(c)
                            .copied()
                            .unwrap_or((f32::NAN, f32::NAN))
                    },
                    |x, y, h| quad(x, y, 1.0, h, color),
                );
            });
            let rect = g.frame_rect(a as f32 + t);
            trace_runs(
                rect,
                width,
                options,
                |c| columns.blended(a, b, t, c),
                |x, y, h| quad(x, y, 1.0, h, inks.highlight),
            );
        }
        WavetableLayout::Strip => {
            for (frame, weight) in [(a, 1.0 - t), (b, t)] {
                if weight > 0.0 && (frame != b || a != b) {
                    let (x, w) = g.cell(frame);
                    quad(x, 0.0, w, g.height, inks.cell.opacity(0.35 * weight));
                }
            }
            g.drawn_frames(|frame| {
                let color = if frame == a || (frame == b && t > 0.0) {
                    inks.highlight
                } else {
                    inks.frames
                };
                trace_runs(
                    g.frame_rect(frame as f32),
                    width,
                    options,
                    |c| {
                        columns
                            .frame(frame)
                            .get(c)
                            .copied()
                            .unwrap_or((f32::NAN, f32::NAN))
                    },
                    |x, y, h| quad(x, y, 1.0, h, color),
                );
            });
            // The position's cursor, at the centre of its (fractional) cell.
            let x = ((a as f32 + t + 0.5) * options.cell_width - g.scroll).round();
            quad(x, 0.0, 1.0, g.height, inks.highlight);
        }
    }
}

/// A wavetable's frames over a [`LiveRing`] of samples, stacked or as a strip. Fills its
/// parent.
pub struct Wavetable {
    table: LiveRing<f32>,
    shared: Rc<Shared>,
    columns: Rc<RefCell<WavetableColumns>>,
    frames_view: Entity<WavetableFrames>,
    /// The source of the gesture in progress and the last position it picked.
    gesture: Option<(Source, f32)>,
    id: Option<ControlId>,
}

impl EventEmitter<WavetableEvent> for Wavetable {}

impl Wavetable {
    /// A view of `table` (give it a capacity of the whole table, frames × frame length).
    pub fn new(table: &LiveRing<f32>, options: WavetableOptions, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let shared = Rc::new(Shared {
                options: Cell::new(options.sanitized()),
                position: Cell::new(0.0),
                scroll: Cell::new(0.0),
                bounds: Cell::new(Bounds::default()),
                renders: Cell::new(0),
            });
            let columns = Rc::new(RefCell::new(WavetableColumns::new()));
            let frames_view = cx.new(|_| WavetableFrames {
                table: table.clone(),
                shared: shared.clone(),
                columns: columns.clone(),
                inks: None,
            });
            let frames_id = frames_view.entity_id();
            table.watch(frames_id, cx);
            let ring = table.clone();
            gpui_kit::App::observe_release(cx, &frames_view, move |_, cx| {
                ring.unwatch(frames_id, cx)
            })
            .detach();
            Self {
                table: table.clone(),
                shared,
                columns,
                frames_view,
                gesture: None,
                id: None,
            }
        })
    }

    /// The table's ring.
    pub fn table(&self) -> &LiveRing<f32> {
        &self.table
    }

    pub fn options(&self) -> WavetableOptions {
        self.shared.options.get()
    }

    /// Whole frames in the table.
    pub fn frames(&self) -> usize {
        self.table.len() / self.options().frame_len.max(1)
    }

    /// The highlighted position, as the host last set it.
    pub fn position(&self) -> f32 {
        self.shared.position.get()
    }

    /// The strip's scroll, in pixels.
    pub fn scroll(&self) -> f32 {
        self.shared.scroll.get()
    }

    /// The frames view's id: the view the table repaints.
    pub fn frames_id(&self) -> EntityId {
        self.frames_view.entity_id()
    }

    /// Times the frames view has rendered (render-count tests).
    pub fn frame_renders(&self) -> usize {
        self.shared.renders.get()
    }

    /// The decimated frames as of the last paint.
    pub fn columns<R>(&self, read: impl FnOnce(&WavetableColumns) -> R) -> Option<R> {
        let columns = self.columns.try_borrow().ok()?;
        Some(read(&columns))
    }

    /// The layout as of the last paint (its size, frames and scroll).
    pub fn geometry(&self) -> WavetableGeometry {
        self.shared.geometry(self.frames())
    }

    /// Host write: highlight `position` (fractional between frames), without an event.
    /// Repaints the frames alone. Needs no window.
    pub fn set_position(&mut self, position: f32, cx: &mut Context<Self>) {
        let position = if position.is_finite() {
            position.max(0.0)
        } else {
            0.0
        };
        if self.shared.position.replace(position) != position {
            gpui_kit::App::notify(cx, self.frames_id());
        }
    }

    /// Host write: every option.
    pub fn set_options(&mut self, options: WavetableOptions, cx: &mut Context<Self>) {
        let options = options.sanitized();
        let old = self.shared.options.replace(options);
        if old != options {
            gpui_kit::App::notify(cx, self.frames_id());
            if (old.surface, old.background, old.layout)
                != (options.surface, options.background, options.layout)
            {
                cx.notify();
            }
        }
    }

    pub fn set_layout(&mut self, layout: WavetableLayout, cx: &mut Context<Self>) {
        self.set_options(self.options().layout(layout), cx);
    }

    /// Strip: scroll by `dx` pixels (clamped at the ends on the next paint).
    pub fn scroll_by(&mut self, dx: f32, cx: &mut Context<Self>) {
        let g = self.geometry();
        let scroll = g.scrolled(g.scroll + dx).scroll;
        if self.shared.scroll.replace(scroll) != scroll {
            gpui_kit::App::notify(cx, self.frames_id());
        }
    }

    /// Strip: scroll the least that brings `frame`'s cell into view.
    pub fn scroll_to(&mut self, frame: usize, cx: &mut Context<Self>) {
        let scroll = self.geometry().scroll_to(frame);
        if self.shared.scroll.replace(scroll) != scroll {
            gpui_kit::App::notify(cx, self.frames_id());
        }
    }

    /// The position a pointer at window coordinates `at` picks, snapped as the options say.
    fn pick_at(&self, at: gpui_kit::Point<Pixels>) -> Option<f32> {
        let g = self.geometry();
        let origin = self.shared.bounds.get().origin;
        let p = g.position_at(f32::from(at.x - origin.x), f32::from(at.y - origin.y))?;
        Some(g.clamp_position(p))
    }

    fn emit_pick(&mut self, position: f32, source: Source, end: bool, cx: &mut Context<Self>) {
        let frame = position.round().max(0.0) as usize;
        cx.emit(if end {
            WavetableEvent::PickEnded {
                position,
                frame,
                source,
            }
        } else {
            WavetableEvent::Picked {
                position,
                frame,
                source,
            }
        });
    }

    fn press(&mut self, at: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(p) = self.pick_at(at) else { return };
        if self.gesture.replace((Source::Pointer, p)).is_none() {
            // Registers the drag's move and release listeners.
            cx.notify();
        }
        self.emit_pick(p, Source::Pointer, false, cx);
    }

    fn drag(&mut self, at: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let Some((source, last)) = self.gesture else {
            return;
        };
        let Some(p) = self.pick_at(at) else { return };
        if p != last {
            self.gesture = Some((source, p));
            self.emit_pick(p, source, false, cx);
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some((source, p)) = self.gesture.take() {
            cx.notify();
            self.emit_pick(p, source, true, cx);
        }
    }

    /// User action: pick `position` (clamped and snapped), emitting [`WavetableEvent::Picked`]
    /// then [`WavetableEvent::PickEnded`] with the bus dispatch's source (`Host` outside one).
    /// Returns the picked position.
    pub fn pick(&mut self, position: f32, cx: &mut Context<Self>) -> f32 {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        let p = self.geometry().clamp_position(position);
        self.emit_pick(p, source, false, cx);
        self.emit_pick(p, source, true, cx);
        p
    }

    /// Register on the window's action bus at `path`: `set_value` with a number picks that
    /// position from shortcuts, scripts or MCP.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "wavetable", Capabilities::SET_VALUE, window, cx);
        view.update(cx, |w, _| w.id = Some(id));
        id
    }

    fn listen(
        owner: &WeakEntity<Self>,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if let Some(view) = owner.upgrade() {
            view.update(cx, f);
        }
    }
}

impl Observe for Wavetable {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::from(f64::from(self.position()))),
            ..Default::default()
        }
    }
}

impl Drive for Wavetable {
    type Action = f32;
    type Output = ();
    fn decode(action: &Action) -> Result<f32, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => action
                .payload
                .as_f64()
                .filter(|p| p.is_finite())
                .map(|p| p as f32)
                .ok_or(ActionError::Invalid("position")),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        position: f32,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.pick(position, cx);
        Ok(())
    }
}

impl Render for Wavetable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.options();
        let theme = GuiraffeTheme::global(cx);
        let well = theme.surfaces().of(options.surface).to_hsla();
        let dragging = self.gesture.is_some();
        let owner = cx.weak_entity();
        let (down, moved, up, up_out, wheel) = (
            owner.clone(),
            owner.clone(),
            owner.clone(),
            owner.clone(),
            owner,
        );
        div()
            .id(SharedString::new_static("wavetable"))
            .debug_selector(|| "wavetable".into())
            .relative()
            .size_full()
            .cursor_pointer()
            .when(options.background, |d| {
                d.bg(well).rounded(px(Size::Sm.radius()))
            })
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                Self::listen(&down, cx, |w, cx| w.press(e.position, cx));
            })
            // Move and release listeners only while a drag is in progress, and the wheel only
            // in the strip: an idle view registers just its press, as Scope does.
            .when(dragging, |d| {
                d.on_mouse_move(move |e: &MouseMoveEvent, _, cx| {
                    if e.dragging() {
                        Self::listen(&moved, cx, |w, cx| w.drag(e.position, cx));
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    Self::listen(&up, cx, |w, cx| w.release(cx));
                })
                .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                    Self::listen(&up_out, cx, |w, cx| w.release(cx));
                })
            })
            .when(options.layout == WavetableLayout::Strip, |d| {
                d.on_scroll(move |e: &ScrollEvent, _, cx| {
                    let d = e.delta.pixel_delta(px(16.0));
                    let dx = f32::from(if d.x == px(0.0) { -d.y } else { -d.x });
                    Self::listen(&wheel, cx, |w, cx| w.scroll_by(dx, cx));
                })
            })
            .child(self.frames_view.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stacked(frames: usize) -> WavetableGeometry {
        WavetableGeometry::new(
            frames,
            400.0,
            200.0,
            WavetableOptions::default().depth(0.25, 0.5),
        )
    }

    fn strip(frames: usize) -> WavetableGeometry {
        WavetableGeometry::new(
            frames,
            300.0,
            100.0,
            WavetableOptions::default()
                .layout(WavetableLayout::Strip)
                .cell_width(100.0),
        )
    }

    #[test]
    fn stacked_frames_step_back_and_up() {
        let g = stacked(5);
        assert_eq!(g.frame_columns(), 300);
        let front = g.frame_rect(0.0);
        assert_eq!(
            front,
            FrameRect {
                x: 0.0,
                y: 100.0,
                w: 300.0,
                h: 100.0
            }
        );
        assert_eq!(
            g.frame_rect(4.0),
            FrameRect {
                x: 100.0,
                y: 0.0,
                w: 300.0,
                h: 100.0
            }
        );
        // Halfway between frames 1 and 2.
        let mid = g.frame_rect(1.5);
        assert_eq!((mid.x, mid.y), (38.0, 63.0));
        // One frame: no depth.
        assert_eq!(
            stacked(1).frame_rect(0.0),
            FrameRect {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 200.0
            }
        );
    }

    #[test]
    fn a_stacked_hit_projects_onto_the_frames() {
        let g = stacked(5);
        // Centres: frame 0 at (150, 150), frame 4 at (250, 50).
        assert_eq!(g.position_at(150.0, 150.0), Some(0.0));
        assert_eq!(g.position_at(250.0, 50.0), Some(4.0));
        let mid = g.position_at(200.0, 100.0).unwrap_or(f32::NAN);
        assert!((mid - 2.0).abs() < 1e-4, "{mid}");
        // Off the ends clamps.
        assert_eq!(g.position_at(0.0, 199.0), Some(0.0));
        assert_eq!(g.position_at(399.0, 0.0), Some(4.0));
        assert_eq!(g.position_at(f32::NAN, 0.0), None);
        assert_eq!(stacked(0).position_at(10.0, 10.0), None);
        // No depth: across the width.
        let flat =
            WavetableGeometry::new(5, 400.0, 200.0, WavetableOptions::default().depth(0.0, 0.0));
        assert_eq!(flat.position_at(200.0, 10.0), Some(2.0));
    }

    #[test]
    fn positions_snap_and_clamp() {
        let g = stacked(5);
        assert_eq!(g.clamp_position(1.4), 1.0);
        assert_eq!(g.clamp_position(9.0), 4.0);
        assert_eq!(g.clamp_position(f32::NAN), 0.0);
        let free = WavetableGeometry::new(5, 1.0, 1.0, WavetableOptions::default().snap(false));
        assert_eq!(free.clamp_position(1.4), 1.4);
    }

    #[test]
    fn a_strip_hit_picks_the_cell_under_the_pointer() {
        let g = strip(10);
        assert_eq!(g.position_at(50.0, 10.0), Some(0.0), "the centre of cell 0");
        assert_eq!(
            g.position_at(100.0, 10.0),
            Some(0.5),
            "between cells 0 and 1"
        );
        assert_eq!(g.position_at(250.0, 10.0), Some(2.0));
        let scrolled = g.scrolled(150.0);
        assert_eq!(scrolled.position_at(50.0, 10.0), Some(1.5));
        assert_eq!(g.scrolled(5000.0).scroll, 700.0, "clamped to the last cell");
        assert_eq!(g.frame_rect(1.0).x, 102.0);
        assert_eq!(g.frame_columns(), 96);
    }

    #[test]
    fn drawn_frames_are_back_to_front_or_in_view() {
        let mut all = Vec::new();
        stacked(4).drawn_frames(|f| all.push(f));
        assert_eq!(all, [3, 2, 1, 0]);
        let mut thinned = Vec::new();
        WavetableGeometry::new(
            256,
            400.0,
            200.0,
            WavetableOptions::default().max_stacked(4),
        )
        .drawn_frames(|f| thinned.push(f));
        assert_eq!(thinned, [255, 170, 85, 0]);
        let mut visible = Vec::new();
        strip(10).scrolled(150.0).drawn_frames(|f| visible.push(f));
        assert_eq!(visible, [1, 2, 3, 4]);
        let mut none = Vec::new();
        stacked(0).drawn_frames(|f| none.push(f));
        assert!(none.is_empty());
    }

    #[test]
    fn scroll_to_brings_a_cell_into_view() {
        let g = strip(10);
        assert_eq!(g.scroll_to(1), 0.0, "already in view");
        assert_eq!(g.scroll_to(5), 300.0);
        assert_eq!(g.scrolled(500.0).scroll_to(2), 200.0);
    }

    #[test]
    fn blend_splits_a_fractional_position() {
        assert_eq!(blend(2.25, 4), (2, 3, 0.25));
        assert_eq!(blend(3.0, 4), (3, 3, 0.0));
        assert_eq!(blend(9.0, 4), (3, 3, 0.0));
        assert_eq!(blend(-1.0, 4), (0, 1, 0.0));
        assert_eq!(blend(f32::NAN, 0), (0, 0, 0.0));
    }

    #[test]
    fn columns_decimate_each_frame_and_rebuild_only_on_change() {
        // Frame `f` is a ramp, steeper with `f`.
        let samples: Vec<f32> = (0..3)
            .flat_map(|f| (0..8).map(move |i| (i as f32 - 3.5) * f as f32 / 4.0))
            .collect();
        let mut version = 1u64;
        let update = |c: &mut WavetableColumns, v: u64, frame_len: usize, width: usize| {
            c.update_with(
                24,
                (v, 24),
                |out| {
                    out.clear();
                    out.extend_from_slice(&samples)
                },
                frame_len,
                width,
            )
        };
        let mut columns = WavetableColumns::new();
        assert!(update(&mut columns, version, 8, 2));
        assert_eq!(columns.frames(), 3);
        assert_eq!(columns.frame(0), [(0.0, 0.0), (0.0, 0.0)]);
        // Bridged: the second column reaches down to the first's top.
        assert_eq!(columns.frame(2), [(-1.75, -0.25), (-0.25, 1.75)]);
        assert_eq!(columns.blended(0, 2, 0.5, 1), (-0.125, 0.875));
        assert!(
            !update(&mut columns, version, 8, 2),
            "unchanged: no rebuild"
        );
        assert!(update(&mut columns, version, 8, 4), "a new width rebuilds");
        version += 1;
        assert!(
            update(&mut columns, version, 8, 4),
            "a new version rebuilds"
        );
        assert_eq!(columns.rebuilds(), 3);
        // A partial trailing frame is ignored.
        assert!(update(&mut columns, version, 5, 4));
        assert_eq!(columns.frames(), 4);
        assert!(columns.frame(9).is_empty());
    }

    #[test]
    fn bad_options_are_clamped() {
        let o = WavetableOptions {
            depth: (f32::NAN, 3.0),
            max_stacked: 0,
            frame_len: 1,
            cell_width: 1.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!((o.depth, o.max_stacked, o.cell_width), ((0.0, 0.9), 2, 4.0));
        assert_eq!(WavetableOptions::default().value_y(0.0, 100.0), 50.0);
        assert_eq!(WavetableOptions::default().value_y(5.0, 100.0), 0.0);
    }
}
