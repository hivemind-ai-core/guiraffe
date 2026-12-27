//! [`WaveformView`]: a static, zoomable peak/RMS view of an audio asset (one lane per
//! channel) from host-supplied [`WaveformPeaks`], with the trimmed region highlighted, a
//! playhead, a time-range selection, and the editing overlays: draggable
//! [`WaveformMarkers`] (start, end, loop with crossfade, slices, warp) with snapping and
//! locks, and fade handles drawing a [`FadeCurve`].
//!
//! The host owns the data and the undo history: drags draw a live preview and emit
//! [`WaveformEvent`]s (`committed: false` while moving, `true` on release); the host writes
//! the result back with [`WaveformView::set_markers`] or [`WaveformView::set_fades`].
//!
//! Time on the view's [`Axis`] is asset frames. Each repaint picks a mip level with
//! [`WaveformPeaks::level_for`] and draws at most one column per pixel into a reused buffer.
//!
//! ```ignore
//! let peaks = Arc::new(WaveformPeaks::from_samples(48_000.0, &[&left, &right], 64, 4)?);
//! let view = WaveformView::new(Some(peaks), cx);
//! cx.subscribe(&view, |_, e: &WaveformEvent, cx| { /* write the clip, record undo */ });
//! ```

use guiraffe_core::{PaintContext, live::LiveCell};
use guiraffe_layout::{LiveFrame, LiveHandle, LiveLayer, Motion, Sources, live_layer};
use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use guiraffe_components::gesture::{GestureExt, GestureStep, Gestures};
use guiraffe_core::{ColorName, GuiraffeTheme, protocol::Source};
use guiraffe_geometry::Modifiers;
use guiraffe_geometry::snap::{Snap, SnapTargets};
use guiraffe_gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla, IntoElement,
    MouseButton, PathBuilder, Pixels, Render, ScrollEvent, TestSupportExt, Window, canvas, div,
    fill, point, prelude::*, px, size,
};

use crate::{
    Axis, SelectionStyle,
    plot::Ink,
    waveform::{
        Column, Fade, FadeCurve, FadeEdge, FadeHandle, MarkerId, MarkerKind, WAVEFORM_SNAP,
        WaveformMarkers, WaveformPeaks, snap_frame,
    },
};

/// Pixels within which a press picks a marker.
const MARKER_REACH: f64 = 5.0;
/// Size of the fade and crossfade handle squares.
const HANDLE: f32 = 8.0;
/// Pixels of vertical travel before a fade drag starts bending its shape.
const BEND_DEADZONE: f64 = 3.0;
/// Pixels of vertical drag that bend a fade's tension by 1.
const BEND_PX: f64 = 100.0;

/// What the user changed. Positions are asset frames.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WaveformEvent {
    /// A marker moved: live while dragging (`committed: false`), then once on release or a
    /// keyboard nudge (`committed: true`, one undo step).
    MarkerMoved {
        id: MarkerId,
        kind: MarkerKind,
        frame: u64,
        committed: bool,
        source: Source,
    },
    /// A press or nudge on a locked marker; nothing moved.
    MarkerLocked { id: MarkerId, source: Source },
    /// A fade's length or shape changed (a horizontal handle drag sets the length, a
    /// vertical one bends the shape's tension).
    FadeChanged {
        edge: FadeEdge,
        fade: Fade,
        committed: bool,
        source: Source,
    },
    /// The loop crossfade length changed.
    LoopCrossfadeChanged {
        frames: u64,
        committed: bool,
        source: Source,
    },
    /// The time-range selection changed (`None`: cleared).
    SelectionChanged {
        range: Option<Range<u64>>,
        source: Source,
    },
    /// A click without a drag moved the playhead here.
    Seek { frame: u64, source: Source },
    /// A drag was abandoned with Escape; drop any live preview.
    DragCancelled { source: Source },
    /// The user zoomed or scrolled. Host writes ([`WaveformView::set_axis`]) never emit it.
    ViewChanged { axis: Axis, source: Source },
}

#[derive(Debug, Clone, PartialEq)]
enum Drag {
    /// Pressed on empty space: a click seeks, a drag selects.
    Select {
        anchor: f64,
        current: f64,
    },
    Marker {
        id: MarkerId,
        frame: u64,
    },
    Fade {
        edge: FadeEdge,
        start_y: f64,
        original: Fade,
        fade: Fade,
    },
    Crossfade {
        frames: u64,
    },
}

/// The theme colours a paint uses, resolved once per render.
#[derive(Clone, Copy)]
struct Palette {
    peak: Hsla,
    rms: Hsla,
    center: Hsla,
    dim: Hsla,
    selection: SelectionStyle,
    region: Hsla,
    loop_fill: Hsla,
    loop_line: Hsla,
    slice: Hsla,
    warp: Hsla,
    locked: Hsla,
    fade: Hsla,
    playhead: Hsla,
    active: Hsla,
}

impl Palette {
    fn new(theme: &GuiraffeTheme) -> Self {
        let body = theme.surfaces().body;
        let color = |c: ColorName| Ink::Color(c).resolve(theme, body).to_hsla();
        let peak = Ink::Accent.resolve(theme, body).to_hsla();
        let loop_line = color(ColorName::Green);
        Self {
            peak: Hsla { a: 0.55, ..peak },
            rms: peak,
            center: theme.surfaces().border.to_hsla(),
            dim: Hsla {
                a: 0.6,
                ..body.to_hsla()
            },
            selection: SelectionStyle::themed(theme),
            region: color(ColorName::Orange),
            loop_fill: Hsla {
                a: 0.12,
                ..loop_line
            },
            loop_line,
            slice: color(ColorName::Violet),
            warp: color(ColorName::Yellow),
            locked: theme.surfaces().dimmed.to_hsla(),
            fade: theme.surfaces().text.to_hsla(),
            playhead: color(ColorName::Red),
            active: theme.surfaces().text.to_hsla(),
        }
    }
}

/// Everything one paint reads: a snapshot of the view with the drag preview applied.
#[derive(Clone)]
struct Frame {
    peaks: Option<Arc<WaveformPeaks>>,
    axis: Axis,
    markers: WaveformMarkers,
    fades: Option<FadeCurve>,
    selection: Option<Range<u64>>,
    active: Option<MarkerId>,
    gain: f32,
    rms: bool,
    palette: Palette,
}

/// A static waveform editor over one asset. See the [module docs](self).
pub struct WaveformView {
    peaks: Option<Arc<WaveformPeaks>>,
    axis: Axis,
    fitted: bool,
    markers: WaveformMarkers,
    fades: Option<FadeCurve>,
    selection: Option<Range<u64>>,
    playhead: LiveHandle<WavePlayhead>,
    snap: Snap,
    /// The host's snap targets (transients, zero crossings, beats), in frames.
    host_targets: SnapTargets,
    /// The current drag's targets: the host's plus the markers it may snap to.
    drag_targets: SnapTargets,
    /// The modifiers held, as of the last pointer event (the snap bypass reads them).
    held: Modifiers,
    gain: f32,
    rms: bool,
    active: Option<MarkerId>,
    drag: Option<Drag>,
    /// Press, click versus drag, capture and Escape.
    gestures: Gestures<()>,
    press: (f64, f64),
    body: crate::measure::BodyCell,
    columns: Rc<RefCell<Vec<Column>>>,
    focus: FocusHandle,
}

impl EventEmitter<WaveformEvent> for WaveformView {}

impl Focusable for WaveformView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WaveformView {
    /// A view of `peaks` (`None` while the asset decodes: a centre line is drawn). It fits
    /// the whole asset on its first layout.
    pub fn new(peaks: Option<Arc<WaveformPeaks>>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let view = cx.weak_entity();
            let gestures =
                Gestures::themed()
                    .only(MouseButton::Left)
                    .on_step(move |step, window, cx| {
                        let Some(v) = view.upgrade() else { return };
                        v.update(cx, |v: &mut Self, cx| v.step(step, window, cx));
                    });
            Self::with_gestures(peaks, gestures, cx)
        })
    }

    fn with_gestures(
        peaks: Option<Arc<WaveformPeaks>>,
        gestures: Gestures<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        let axis = Self::bounded(Axis::new(0.0, 1.0, 1.0));
        let playhead = live_layer(
            WavePlayhead {
                cell: LiveCell::new(None, cx),
                axis,
                color: guiraffe_gpui::transparent_black(),
            },
            cx,
        );
        Self {
            gestures,
            peaks,
            axis,
            fitted: false,
            markers: WaveformMarkers::default(),
            fades: None,
            selection: None,
            playhead,
            snap: WAVEFORM_SNAP,
            host_targets: SnapTargets::new(),
            drag_targets: SnapTargets::new(),
            held: Modifiers::NONE,
            gain: 1.0,
            rms: true,
            active: None,
            drag: None,
            press: (0.0, 0.0),
            body: Default::default(),
            columns: Rc::new(RefCell::new(Vec::new())),
            focus: cx.focus_handle(),
        }
    }

    /// One step of the pointer gesture (positions local to the view).
    fn step(&mut self, step: GestureStep<()>, window: &mut Window, cx: &mut Context<Self>) {
        let at = |p: guiraffe_gpui::Point<Pixels>| {
            (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)))
        };
        match step {
            GestureStep::Press(p) => {
                self.held = p.modifiers;
                let (x, y) = at(p.position);
                self.press(x, y, window, cx);
            }
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                self.held = d.modifiers;
                let (x, y) = at(d.position);
                self.moved(x, y, false, false, cx);
            }
            GestureStep::End(d) => {
                self.held = d.modifiers;
                let (x, y) = at(d.position);
                self.moved(x, y, true, false, cx);
            }
            GestureStep::Click(c) => {
                let (x, y) = at(c.position);
                self.moved(x, y, true, true, cx);
            }
            GestureStep::Cancel(_) => {
                self.cancel_drag(cx);
            }
            GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    fn bounded(mut axis: Axis) -> Axis {
        // Zoom in to 1/64 frame per pixel; out without limit.
        axis.min_scale = 1.0 / 64.0;
        axis.scale = axis.scale.clamp(axis.min_scale, axis.max_scale);
        axis
    }

    fn frames(&self) -> u64 {
        self.peaks.as_ref().map_or(0, |p| p.frames())
    }

    /// Replace the peaks (for example when decoding finishes). Keeps the view unless the
    /// asset length changed, when it fits again.
    pub fn set_peaks(&mut self, peaks: Option<Arc<WaveformPeaks>>, cx: &mut Context<Self>) {
        let frames = peaks.as_ref().map(|p| p.frames());
        if frames != self.peaks.as_ref().map(|p| p.frames()) {
            self.fitted = false;
        }
        self.peaks = peaks;
        cx.notify();
    }

    pub fn peaks(&self) -> Option<&Arc<WaveformPeaks>> {
        self.peaks.as_ref()
    }

    /// The markers to draw and edit. The view never changes them itself.
    pub fn set_markers(&mut self, markers: WaveformMarkers, cx: &mut Context<Self>) {
        if self.markers != markers {
            if self.active.is_some_and(|id| markers.get(id).is_none()) {
                self.active = None;
            }
            self.markers = markers;
            cx.notify();
        }
    }

    pub fn markers(&self) -> &WaveformMarkers {
        &self.markers
    }

    /// The region's fades (`None`: no fade handles).
    pub fn set_fades(&mut self, fades: Option<FadeCurve>, cx: &mut Context<Self>) {
        if self.fades != fades {
            self.fades = fades;
            cx.notify();
        }
    }

    pub fn fades(&self) -> Option<FadeCurve> {
        self.fades
    }

    /// Where the playhead is, in frames (`None`: not shown).
    pub fn playhead(&self) -> Option<u64> {
        self.playhead.read(|p| p.cell.get())
    }

    /// Moves the playhead: writes [`WaveformView::playhead_cell`].
    pub fn set_playhead(&self, frame: Option<u64>) {
        self.playhead.read(|p| p.cell.set(frame));
    }

    /// The playhead's live position. Write it from any thread during playback
    /// (`wave.read(cx).playhead_cell().set(Some(frame))`): only the playhead repaints, not
    /// the waveform.
    pub fn playhead_cell(&self) -> LiveCell<Option<u64>> {
        self.playhead.read(|p| p.cell.clone())
    }

    /// Read the playhead from `cell` instead, so views share one transport position.
    pub fn set_playhead_cell(&mut self, cell: LiveCell<Option<u64>>, cx: &mut Context<Self>) {
        let old = self.playhead_cell();
        self.playhead.update(cx, |p| p.cell = cell.clone());
        crate::live_playhead::rewatch(&self.playhead, &old, &cell, cx);
    }

    /// Set the time-range selection silently (no event).
    pub fn set_selection(&mut self, range: Option<Range<u64>>, cx: &mut Context<Self>) {
        let range = range.filter(|r| r.end > r.start);
        if self.selection != range {
            self.selection = range;
            cx.notify();
        }
    }

    pub fn selection(&self) -> Option<Range<u64>> {
        self.selection.clone()
    }

    /// How marker, fade and range drags snap, in frames ([`WAVEFORM_SNAP`] by default).
    /// With `snap.targets`, drags snap to the host targets and the other markers.
    pub fn set_snap(&mut self, snap: Snap, cx: &mut Context<Self>) {
        if self.snap != snap {
            self.snap = snap;
            cx.notify();
        }
    }

    pub fn snap(&self) -> &Snap {
        &self.snap
    }

    /// The host's snap targets in frames (transients, zero crossings, beats).
    pub fn set_snap_targets(&mut self, targets: SnapTargets) {
        self.host_targets = targets;
        self.host_targets.sort();
    }

    /// Set the visible window silently (no event). The width follows the layout.
    pub fn set_axis(&mut self, axis: Axis, cx: &mut Context<Self>) {
        let mut axis = Self::bounded(axis);
        axis.width = self.axis.width;
        self.fitted = true;
        if self.axis != axis {
            self.axis = axis;
            cx.notify();
        }
    }

    /// The visible window as the shared [`guiraffe_geometry::ViewTransform`] (frames on x).
    pub fn transform(&self) -> guiraffe_geometry::ViewTransform {
        self.axis.transform()
    }

    /// Show the frames `t` shows on x (a `Viewport`'s transform), keeping this view's width.
    pub fn set_transform(&mut self, t: guiraffe_geometry::ViewTransform, cx: &mut Context<Self>) {
        let mut axis = self.axis;
        axis.set_from_transform_x(&guiraffe_geometry::ViewTransform {
            size: (self.axis.width as f32, 0.0),
            ..t
        });
        self.set_axis(axis, cx);
    }

    /// The visible window over asset frames.
    pub fn axis(&self) -> Axis {
        self.axis
    }

    /// Show the whole asset.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        let frames = self.frames();
        if frames > 0 {
            self.axis.fit(0.0, frames as f64, 0.0);
            self.fitted = true;
            cx.notify();
        }
    }

    /// A display gain (linear, clamped to `0..=16`) applied to the drawn peaks, such as the
    /// clip gain.
    pub fn set_gain(&mut self, gain: f32, cx: &mut Context<Self>) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 16.0)
        } else {
            1.0
        };
        if self.gain != gain {
            self.gain = gain;
            cx.notify();
        }
    }

    /// Draw the RMS layer inside the peaks (on by default).
    pub fn set_show_rms(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.rms != show {
            self.rms = show;
            cx.notify();
        }
    }

    /// The marker last pressed; Left and Right nudge it.
    pub fn active_marker(&self) -> Option<MarkerId> {
        self.active
    }

    pub fn set_active_marker(&mut self, id: Option<MarkerId>, cx: &mut Context<Self>) {
        if self.active != id {
            self.active = id;
            cx.notify();
        }
    }

    /// Whether a pointer drag is in progress.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Abandon a drag in progress: the preview is dropped and
    /// [`WaveformEvent::DragCancelled`] emitted. Escape does the same.
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        self.gestures.cancel();
        if self.drag.take().is_none() {
            return false;
        }
        cx.emit(WaveformEvent::DragCancelled {
            source: Source::Keyboard,
        });
        cx.notify();
        true
    }

    fn local(&self, p: guiraffe_gpui::Point<Pixels>) -> (f64, f64) {
        let b = self.body.get();
        (
            f64::from(f32::from(p.x - b.origin.x)),
            f64::from(f32::from(p.y - b.origin.y)),
        )
    }

    fn height(&self) -> f64 {
        f64::from(f32::from(self.body.get().size.height))
    }

    fn region(&self) -> Range<u64> {
        self.markers.region(self.frames())
    }

    /// The fade handle whose square is under `(x, y)`.
    fn fade_at(&self, x: f64, y: f64) -> Option<FadeEdge> {
        let fades = self.fades?;
        if y > f64::from(HANDLE) + 4.0 {
            return None;
        }
        FadeHandle::of(&fades, &self.region())
            .into_iter()
            .find(|h| (self.axis.x(h.frame as f64) - x).abs() <= f64::from(HANDLE))
            .map(|h| h.edge)
    }

    /// Whether `(x, y)` is on the loop crossfade handle.
    fn crossfade_at(&self, x: f64, y: f64) -> bool {
        let Some(range) = self.markers.loop_range() else {
            return false;
        };
        let at = range.end.saturating_sub(self.markers.loop_crossfade);
        y >= self.height() - f64::from(HANDLE) - 4.0
            && (self.axis.x(at as f64) - x).abs() <= f64::from(HANDLE)
    }

    fn press(&mut self, x: f64, y: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.press = (x, y);
        // The drag's targets, once per press: a marker never snaps to itself.
        let skip = self.markers.hit(&self.axis, x, MARKER_REACH);
        if self.snap.targets {
            self.markers
                .snap_targets_into(skip, &self.host_targets, &mut self.drag_targets);
        } else {
            self.drag_targets.clear();
        }
        if let (Some(edge), Some(fades)) = (self.fade_at(x, y), self.fades) {
            let fade = fades.get(edge);
            self.drag = Some(Drag::Fade {
                edge,
                start_y: y,
                original: fade,
                fade,
            });
            cx.notify();
            return;
        }
        if self.crossfade_at(x, y) {
            self.drag = Some(Drag::Crossfade {
                frames: self.markers.loop_crossfade,
            });
            cx.notify();
            return;
        }
        if let Some(id) = self.markers.hit(&self.axis, x, MARKER_REACH) {
            self.active = Some(id);
            cx.notify();
            match self.markers.get(id) {
                Some(m) if m.locked => cx.emit(WaveformEvent::MarkerLocked {
                    id,
                    source: Source::Pointer,
                }),
                Some(m) => self.drag = Some(Drag::Marker { id, frame: m.frame }),
                None => {}
            }
            return;
        }
        self.drag = Some(Drag::Select {
            anchor: x,
            current: x,
        });
        cx.notify();
    }

    fn frame_at(&self, x: f64) -> u64 {
        let t = self.axis.t(x);
        if t.is_finite() {
            t.round().clamp(0.0, self.frames() as f64) as u64
        } else {
            0
        }
    }

    fn snapped(&self, x: f64) -> u64 {
        let t = snap_frame(
            self.axis.t(x),
            &self.axis,
            &self.snap,
            &self.drag_targets,
            &self.held,
        )
        .value;
        if t.is_finite() {
            t.round().clamp(0.0, self.frames() as f64) as u64
        } else {
            0
        }
    }

    /// The pointer moved during a press (`committed`: released there; `clicked`: without
    /// passing the drag threshold).
    fn moved(&mut self, x: f64, y: f64, committed: bool, clicked: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let frames = self.frames();
        let event = match drag {
            Drag::Select { anchor, .. } => {
                self.drag = Some(Drag::Select { anchor, current: x });
                if committed {
                    self.drag = None;
                    if clicked {
                        let frame = self.frame_at(x);
                        self.set_playhead(Some(frame));
                        Some(WaveformEvent::Seek {
                            frame,
                            source: Source::Pointer,
                        })
                    } else {
                        let (a, b) = (self.snapped(anchor), self.snapped(x));
                        let range = (a.min(b)..a.max(b)).clone();
                        self.selection = (range.end > range.start).then_some(range.clone());
                        Some(WaveformEvent::SelectionChanged {
                            range: self.selection.clone(),
                            source: Source::Pointer,
                        })
                    }
                } else {
                    None
                }
            }
            Drag::Marker { id, .. } => {
                let snapped = snap_frame(
                    self.axis.t(x),
                    &self.axis,
                    &self.snap,
                    &self.drag_targets,
                    &self.held,
                );
                let frame = self.markers.snap_drag(id, snapped, frames);
                self.drag = (!committed).then_some(Drag::Marker { id, frame });
                let kind = self.markers.get(id).map(|m| m.kind);
                kind.map(|kind| WaveformEvent::MarkerMoved {
                    id,
                    kind,
                    frame,
                    committed,
                    source: Source::Pointer,
                })
            }
            Drag::Fade {
                edge,
                start_y,
                original,
                ..
            } => {
                let fades = self.fades.unwrap_or_default();
                let region = self.region();
                let handle = FadeHandle { edge, frame: 0 };
                let length = handle.length_at(&fades, &region, self.snapped(x));
                // Dragging up bends a fade-in toward a slow start (and a fade-out the same
                // way, mirrored).
                let bend = (start_y - y) / BEND_PX;
                let shape = if (y - start_y).abs() >= BEND_DEADZONE {
                    original.shape.bend(bend)
                } else {
                    original.shape
                };
                let fade = Fade {
                    frames: length,
                    shape,
                };
                self.drag = (!committed).then_some(Drag::Fade {
                    edge,
                    start_y,
                    original,
                    fade,
                });
                Some(WaveformEvent::FadeChanged {
                    edge,
                    fade,
                    committed,
                    source: Source::Pointer,
                })
            }
            Drag::Crossfade { .. } => {
                let range = self.markers.loop_range().unwrap_or(0..0);
                let at = self.snapped(x).clamp(range.start, range.end);
                let frames = range.end - at;
                self.drag = (!committed).then_some(Drag::Crossfade { frames });
                Some(WaveformEvent::LoopCrossfadeChanged {
                    frames,
                    committed,
                    source: Source::Pointer,
                })
            }
        };
        cx.notify();
        if let Some(e) = event {
            cx.emit(e);
        }
    }

    /// Nudge the active marker by `frames` (Left/Right, Shift for ten times).
    fn nudge(&mut self, delta: i64, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.active else {
            return false;
        };
        let Some(m) = self.markers.get(id) else {
            return false;
        };
        if m.locked {
            cx.emit(WaveformEvent::MarkerLocked {
                id,
                source: Source::Keyboard,
            });
            return true;
        }
        let target = m.frame.saturating_add_signed(delta);
        let frame = self.markers.constrain(id, target, self.frames());
        cx.emit(WaveformEvent::MarkerMoved {
            id,
            kind: m.kind,
            frame,
            committed: true,
            source: Source::Keyboard,
        });
        true
    }

    fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(16.0));
        let (dx, dy) = (f64::from(f32::from(d.x)), f64::from(f32::from(d.y)));
        let (x, _) = self.local(e.position);
        let before = self.axis;
        if e.modifiers.control || e.modifiers.platform {
            self.axis.zoom_at(x, 1.002_f64.powf(dy));
        } else {
            let pan = if dx != 0.0 { dx } else { dy };
            self.axis.pan_px(-pan);
        }
        // Keep some of the asset in view.
        let frames = self.frames() as f64;
        let span = self.axis.end() - self.axis.start;
        self.axis.start = self
            .axis
            .start
            .clamp(-span * 0.5, (frames - span * 0.5).max(0.0));
        if self.axis != before {
            self.fitted = true;
            cx.notify();
            cx.emit(WaveformEvent::ViewChanged {
                axis: self.axis,
                source: Source::Pointer,
            });
        }
    }

    /// The snapshot one paint draws, with the drag preview applied.
    fn frame(&self, palette: Palette) -> Frame {
        let mut markers = self.markers.clone();
        let mut fades = self.fades;
        let mut selection = self.selection.clone();
        match &self.drag {
            Some(Drag::Marker { id, frame }) => {
                if let Some(m) = markers.markers.iter_mut().find(|m| m.id == *id) {
                    m.frame = *frame;
                }
            }
            Some(Drag::Fade { edge, fade, .. }) => {
                if let Some(f) = fades.as_mut() {
                    f.set(*edge, *fade);
                }
            }
            Some(Drag::Crossfade { frames }) => markers.loop_crossfade = *frames,
            Some(Drag::Select { anchor, current }) if current != anchor => {
                let (a, b) = (self.frame_at(*anchor), self.frame_at(*current));
                selection = Some(a.min(b)..a.max(b));
            }
            _ => {}
        }
        Frame {
            peaks: self.peaks.clone(),
            axis: self.axis,
            markers,
            fades,
            selection,
            active: self.active,
            gain: self.gain,
            rms: self.rms,
            palette,
        }
    }
}

fn quad(p: &mut PaintContext<'_>, b: Bounds<Pixels>, x: f64, y: f64, w: f64, h: f64, color: Hsla) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let origin = b.origin + point(px(x as f32), px(y as f32));
    p.paint_quad(fill(
        Bounds::new(origin, size(px(w as f32), px(h as f32))),
        color,
    ));
}

fn paint(f: &Frame, p: &mut PaintContext<'_>, columns: &mut Vec<Column>) {
    let b = p.bounds();
    let width = f64::from(f32::from(b.size.width));
    let height = f64::from(f32::from(b.size.height));
    let palette = &f.palette;
    let axis = f.axis;
    let frames = f.peaks.as_ref().map_or(0, |p| p.frames());
    let region = f.markers.region(frames);
    let clip_x = |t: f64| axis.x(t).clamp(-1.0, width + 1.0);

    // Loop band under the peaks.
    if let Some(range) = f.markers.loop_range() {
        let (a, z) = (clip_x(range.start as f64), clip_x(range.end as f64));
        quad(p, b, a, 0.0, z - a, height, palette.loop_fill);
        if f.markers.loop_crossfade > 0 {
            let c = clip_x(range.end.saturating_sub(f.markers.loop_crossfade) as f64);
            quad(p, b, c, 0.0, z - c, height, palette.loop_fill);
        }
    }
    if let Some(sel) = &f.selection {
        let (a, z) = (clip_x(sel.start as f64), clip_x(sel.end as f64));
        quad(p, b, a, 0.0, z - a, height, palette.selection.fill);
    }

    // Peaks, one lane per channel.
    let channels = f.peaks.as_ref().map_or(1, |p| p.channels().max(1));
    let lane = (height - (channels as f64 - 1.0)) / channels as f64;
    for ch in 0..channels {
        let top = ch as f64 * (lane + 1.0);
        let half = lane / 2.0;
        let mid = top + half;
        quad(p, b, 0.0, mid.floor(), width, 1.0, palette.center);
        let Some(peaks) = &f.peaks else { continue };
        peaks.columns(ch, &axis, columns);
        for c in columns.iter() {
            let t = axis.t(f64::from(c.x) + 0.5).max(0.0) as u64;
            let g = f64::from(f.gain)
                * f.fades
                    .filter(|_| region.contains(&t))
                    .map_or(1.0, |fades| fades.gain_at(region.clone(), t));
            let (lo, hi) = (
                (f64::from(c.min) * g).clamp(-1.0, 1.0),
                (f64::from(c.max) * g).clamp(-1.0, 1.0),
            );
            let y = mid - hi * half;
            quad(
                p,
                b,
                f64::from(c.x),
                y,
                1.0,
                ((hi - lo) * half).max(1.0),
                palette.peak,
            );
            if f.rms {
                let r = (f64::from(c.rms) * g).min(hi.abs().max(lo.abs()));
                quad(
                    p,
                    b,
                    f64::from(c.x),
                    mid - r * half,
                    1.0,
                    (2.0 * r * half).max(1.0),
                    palette.rms,
                );
            }
        }
    }

    // Outside the trimmed region is dimmed; its edges are drawn in the region colour.
    if frames > 0 {
        let (a, z) = (clip_x(region.start as f64), clip_x(region.end as f64));
        quad(p, b, 0.0, 0.0, a.max(0.0), height, palette.dim);
        quad(p, b, z, 0.0, width - z, height, palette.dim);
    }

    // Fade curves and handles.
    if let Some(fades) = f.fades.filter(|_| frames > 0) {
        for edge in [FadeEdge::In, FadeEdge::Out] {
            let fade = fades.get(edge);
            if fade.frames == 0 {
                continue;
            }
            let (from, to) = match edge {
                FadeEdge::In => (region.start, region.start + fade.frames),
                FadeEdge::Out => (region.end - fade.frames.min(region.end), region.end),
            };
            let (xa, xz) = (axis.x(from as f64), axis.x(to as f64));
            let (lo, hi) = (xa.max(0.0), xz.min(width));
            if hi <= lo {
                continue;
            }
            let mut path = PathBuilder::stroke(px(1.5));
            let n = ((hi - lo) / 2.0).ceil().max(1.0) as usize;
            for i in 0..=n {
                let x = lo + (hi - lo) * i as f64 / n as f64;
                let u = (x - xa) / (xz - xa).max(f64::EPSILON);
                let g = match edge {
                    FadeEdge::In => fade.shape.gain(u),
                    FadeEdge::Out => fade.shape.gain(1.0 - u),
                };
                let pt = b.origin + point(px(x as f32), px(((1.0 - g) * (height - 1.0)) as f32));
                if i == 0 {
                    path.move_to(pt);
                } else {
                    path.line_to(pt);
                }
            }
            if let Ok(path) = path.build() {
                p.paint_path(path, palette.fade);
            }
        }
        for h in FadeHandle::of(&fades, &region) {
            let x = axis.x(h.frame as f64) - f64::from(HANDLE) / 2.0;
            quad(
                p,
                b,
                x,
                0.0,
                f64::from(HANDLE),
                f64::from(HANDLE),
                palette.fade,
            );
        }
    }

    // Markers.
    for m in &f.markers.markers {
        let x = axis.x(m.frame as f64);
        if !(-4.0..=width + 4.0).contains(&x) {
            continue;
        }
        let color = if m.locked {
            palette.locked
        } else {
            match m.kind {
                MarkerKind::Start | MarkerKind::End => palette.region,
                MarkerKind::LoopStart | MarkerKind::LoopEnd => palette.loop_line,
                MarkerKind::Slice => palette.slice,
                MarkerKind::Warp => palette.warp,
            }
        };
        let line = if f.active == Some(m.id) { 2.0 } else { 1.0 };
        quad(p, b, x.floor(), 0.0, line, height, color);
        // A flag shows which side the marker opens: right for starts, left for ends.
        let (fx, fy) = match m.kind {
            MarkerKind::Start | MarkerKind::LoopStart | MarkerKind::Slice => (x, 0.0),
            MarkerKind::End | MarkerKind::LoopEnd => (x - 6.0, 0.0),
            MarkerKind::Warp => (x - 3.0, height - 6.0),
        };
        quad(p, b, fx, fy, 6.0, 6.0, color);
        if f.active == Some(m.id) {
            quad(p, b, fx + 2.0, fy + 2.0, 2.0, 2.0, palette.active);
        }
    }
    if let Some(range) = f.markers.loop_range() {
        let at = range.end.saturating_sub(f.markers.loop_crossfade) as f64;
        let x = axis.x(at) - f64::from(HANDLE) / 2.0;
        let y = height - f64::from(HANDLE);
        quad(
            p,
            b,
            x,
            y,
            f64::from(HANDLE),
            f64::from(HANDLE),
            palette.loop_line,
        );
    }
}

/// The playhead over the waveform: a move repaints this line alone.
struct WavePlayhead {
    cell: LiveCell<Option<u64>>,
    axis: Axis,
    color: Hsla,
}

impl LiveLayer for WavePlayhead {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.cell);
    }

    fn paint(&mut self, _: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        if let Some(frame) = self.cell.get() {
            let b = p.bounds();
            let x = self.axis.x(frame as f64);
            if (0.0..=f64::from(f32::from(b.size.width))).contains(&x) {
                let height = f64::from(f32::from(b.size.height));
                quad(p, b, x.floor(), 0.0, 1.0, height, self.color);
            }
        }
        Motion::Settled
    }
}

impl Render for WaveformView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        if let Some(w) = crate::measure::width(&self.body) {
            self.axis.set_width(w);
            if !self.fitted && self.frames() > 0 {
                self.axis.fit(0.0, self.frames() as f64, 0.0);
                self.fitted = true;
            }
        }
        let palette = Palette::new(&theme);
        let (axis, color) = (self.axis, palette.playhead);
        if self.playhead.read(|p| p.axis != axis || p.color != color) {
            self.playhead.update(cx, |p| {
                p.axis = axis;
                p.color = color;
            });
        }
        let frame = self.frame(palette);
        let columns = self.columns.clone();
        let body = self.body.clone();
        let owner = cx.entity_id();
        let root = div()
            .id("waveform-view")
            .test_support()
            .debug_selector(|| "waveform-view".into())
            .relative()
            .size_full()
            .min_h(px(32.))
            .overflow_hidden()
            .role(guiraffe_gpui::Role::Group)
            .aria_label("Waveform")
            .track_focus(&self.focus.clone().tab_stop(true))
            .bg(theme.surfaces().body.to_hsla())
            .child(
                canvas(
                    move |b, _, cx| crate::measure::record(&body, b, cx, owner),
                    move |b, _, window, cx| {
                        let mut columns = columns.borrow_mut();
                        paint(&frame, &mut PaintContext::new(b, window, cx), &mut columns);
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(self.playhead.region().absolute().top_0().left_0())
            .gestures(&self.gestures)
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| v.wheel(e, cx)))
            .on_key_down(cx.listener(|v, e: &guiraffe_gpui::KeyDownEvent, _, cx| {
                let m = e.keystroke.modifiers;
                let step = (v.axis.scale.round() as i64).max(1) * if m.shift { 10 } else { 1 };
                let handled = match e.keystroke.key.as_str() {
                    "left" if !m.control && !m.platform => v.nudge(-step, cx),
                    "right" if !m.control && !m.platform => v.nudge(step, cx),
                    _ => false,
                };
                if handled {
                    cx.stop_propagation();
                }
            }));
        guiraffe_core::focus_ring(
            root,
            guiraffe_core::ring_visible(&self.focus, window),
            px(0.),
            theme
                .state(
                    guiraffe_core::StateKind::FocusRing,
                    guiraffe_core::Variant::Light,
                    None,
                )
                .border,
        )
    }
}

/// What a point on a [`WaveformView`] is over, in the order a press grabs.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum WaveHit {
    /// A fade handle (top corners of the region).
    Fade(FadeEdge),
    /// The loop crossfade handle.
    Crossfade,
    /// A marker (start, end, loop, slice or warp); slices are markers of kind `Slice`.
    Marker(MarkerId),
    /// The waveform at this frame (where a press starts a selection).
    Sample(u64),
}

impl guiraffe_components::hit::HitTest for WaveformView {
    type Target = WaveHit;

    /// `local` is relative to the waveform body.
    fn hit(&self, local: guiraffe_gpui::Point<Pixels>, _: &App) -> Option<WaveHit> {
        let (x, y) = (f64::from(f32::from(local.x)), f64::from(f32::from(local.y)));
        if x < 0. || y < 0. || x > self.axis.width || y > self.height() {
            return None;
        }
        if let Some(edge) = self.fade_at(x, y) {
            return Some(WaveHit::Fade(edge));
        }
        if self.crossfade_at(x, y) {
            return Some(WaveHit::Crossfade);
        }
        if let Some(id) = self.markers.hit(&self.axis, x, MARKER_REACH) {
            return Some(WaveHit::Marker(id));
        }
        Some(WaveHit::Sample(self.frame_at(x)))
    }

    /// The markers within body-local `rect`'s x span, as [`WaveHit::Marker`].
    fn hits_in(&self, rect: guiraffe_gpui::Bounds<Pixels>, _: &App, out: &mut Vec<WaveHit>) {
        let x0 = f64::from(f32::from(rect.origin.x));
        let x1 = x0 + f64::from(f32::from(rect.size.width));
        out.extend(
            self.markers
                .markers
                .iter()
                .filter(|m| (x0..=x1).contains(&self.axis.x(m.frame as f64)))
                .map(|m| WaveHit::Marker(m.id)),
        );
    }
}
