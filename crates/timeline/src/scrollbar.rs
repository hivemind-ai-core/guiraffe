//! A scrollbar over a range, shared by [`TracksView`](crate::TracksView) and
//! [`DopeSheet`](crate::DopeSheet): the thumb shows the visible part of the content, a drag
//! pans, a press on the track pages, and (when zoomable) a drag on either thumb edge moves
//! that edge alone, zooming the view as in Ableton or Bitwig.
//!
//! The geometry ([`ScrollGeometry`]) and the drag math ([`ScrollGrip`]) are pure; the
//! element ([`RangeScrollbar`]) paints and routes the pointer and hands each new view range
//! to its `on_change`.
//!
//! ```ignore
//! RangeScrollbar::new("time-bar", &state, ScrollOrientation::Horizontal)
//!     .content(0.0, 120.0)
//!     .view(10.0, 40.0)
//!     .zoomable(0.01)
//!     .on_change(|(start, end), window, cx| { /* write the view */ })
//! ```

use std::{cell::Cell, rc::Rc};

use guiraffe_core::GuiraffeTheme;
use guiraffe_gpui::{
    App, Bounds, CursorStyle, DispatchPhase, ElementId, EntityId, Hsla, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, Styled,
    Window, canvas, div, prelude::*, px,
};

/// Which way the bar runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollOrientation {
    Horizontal,
    Vertical,
}

/// The part of a bar under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPart {
    /// The track before the thumb: a press pages back.
    Before,
    /// The track after the thumb: a press pages forward.
    After,
    /// The thumb body: a drag pans.
    Thumb,
    /// The thumb's leading edge (zoomable bars): a drag moves the view start.
    StartEdge,
    /// The thumb's trailing edge (zoomable bars): a drag moves the view end.
    EndEdge,
}

/// The shortest thumb drawn, in pixels, so a tiny view stays grabbable.
pub const MIN_THUMB: f64 = 16.0;
/// How far into the thumb from each end an edge grab reaches, in pixels.
pub const EDGE_GRIP: f64 = 6.0;

/// A bar's geometry: the content and view ranges in content units over a track `track`
/// pixels long. Pure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollGeometry {
    /// The scrollable extent `(lo, hi)`; the view is always inside [`Self::bounds`].
    pub content: (f64, f64),
    /// The visible range `(start, end)`.
    pub view: (f64, f64),
    /// The track length in pixels.
    pub track: f64,
}

fn finite_range((a, b): (f64, f64)) -> (f64, f64) {
    let a = if a.is_finite() { a } else { 0.0 };
    let b = if b.is_finite() { b } else { a };
    if b >= a { (a, b) } else { (b, a) }
}

impl ScrollGeometry {
    pub fn new(content: (f64, f64), view: (f64, f64), track: f64) -> Self {
        Self {
            content: finite_range(content),
            view: finite_range(view),
            track: if track.is_finite() {
                track.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// The range the thumb moves over: the content and the view together.
    pub fn bounds(&self) -> (f64, f64) {
        (
            self.content.0.min(self.view.0),
            self.content.1.max(self.view.1),
        )
    }

    /// Whether the view shows everything (the thumb fills the track).
    pub fn covers(&self) -> bool {
        let (lo, hi) = self.bounds();
        self.view.0 <= lo && self.view.1 >= hi
    }

    /// The thumb as `(offset, length)` in pixels along the track. A short thumb is lengthened
    /// to [`MIN_THUMB`] (or the track, if shorter) and its travel shrinks to match.
    pub fn thumb(&self) -> (f64, f64) {
        let (lo, hi) = self.bounds();
        let span = hi - lo;
        if span <= 0.0 || self.track <= 0.0 {
            return (0.0, self.track);
        }
        let view = self.view.1 - self.view.0;
        let len = (view / span * self.track)
            .max(MIN_THUMB.min(self.track))
            .min(self.track);
        let travel = span - view;
        let offset = if travel > 0.0 {
            (self.view.0 - lo) / travel * (self.track - len)
        } else {
            0.0
        };
        (offset.clamp(0.0, self.track - len), len)
    }

    /// The part under `pos` pixels along the track. Edges only count on zoomable bars and on
    /// a thumb long enough to keep a body to pan with.
    pub fn part_at(&self, pos: f64, zoomable: bool) -> ScrollPart {
        let (offset, len) = self.thumb();
        if pos < offset {
            return ScrollPart::Before;
        }
        if pos > offset + len {
            return ScrollPart::After;
        }
        if zoomable && len >= 3.0 * EDGE_GRIP {
            if pos <= offset + EDGE_GRIP {
                return ScrollPart::StartEdge;
            }
            if pos >= offset + len - EDGE_GRIP {
                return ScrollPart::EndEdge;
            }
        }
        ScrollPart::Thumb
    }

    /// The view after a track press: one view length back or forward, held in bounds.
    pub fn page(&self, part: ScrollPart) -> (f64, f64) {
        let span = self.view.1 - self.view.0;
        let shift = match part {
            ScrollPart::Before => -span,
            ScrollPart::After => span,
            _ => 0.0,
        };
        self.pan_by(shift)
    }

    /// The view moved by `dt` content units, held in bounds.
    pub fn pan_by(&self, dt: f64) -> (f64, f64) {
        let (lo, hi) = self.bounds();
        let span = self.view.1 - self.view.0;
        let start = (self.view.0 + dt).clamp(lo, (hi - span).max(lo));
        (start, start + span)
    }

    /// Start a drag on `part` at `pos` pixels. `min_span` is the shortest view an edge drag
    /// may leave. `None` for the track (a press there pages instead).
    pub fn grip(&self, part: ScrollPart, pos: f64, min_span: f64) -> Option<ScrollGrip> {
        matches!(
            part,
            ScrollPart::Thumb | ScrollPart::StartEdge | ScrollPart::EndEdge
        )
        .then_some(ScrollGrip {
            part,
            press: pos,
            geometry: *self,
            min_span: if min_span.is_finite() {
                min_span.max(0.0)
            } else {
                0.0
            },
        })
    }
}

/// A thumb drag in progress: the part grabbed and the geometry at the press. Pure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollGrip {
    pub part: ScrollPart,
    /// Where the press landed, in pixels along the track.
    pub press: f64,
    /// The bar when the drag began; the drag maps against it, so the content growing under
    /// the pointer doesn't feed back.
    pub geometry: ScrollGeometry,
    pub min_span: f64,
}

impl ScrollGrip {
    /// The view with the pointer at `pos` pixels along the track.
    pub fn drag_to(&self, pos: f64) -> (f64, f64) {
        let g = &self.geometry;
        let (lo, hi) = g.bounds();
        let dpx = if pos.is_finite() {
            pos - self.press
        } else {
            0.0
        };
        let (start, end) = g.view;
        match self.part {
            ScrollPart::Thumb => {
                let (_, len) = g.thumb();
                let travel_px = g.track - len;
                let travel = (hi - lo) - (end - start);
                if travel_px <= 0.0 || travel <= 0.0 {
                    return g.view;
                }
                g.pan_by(dpx * travel / travel_px)
            }
            ScrollPart::StartEdge | ScrollPart::EndEdge => {
                if g.track <= 0.0 {
                    return g.view;
                }
                let dt = dpx * (hi - lo) / g.track;
                let min = self.min_span.min(end - start);
                if self.part == ScrollPart::StartEdge {
                    ((start + dt).clamp(lo, end - min), end)
                } else {
                    (start, (end + dt).clamp(start + min, hi))
                }
            }
            ScrollPart::Before | ScrollPart::After => g.view,
        }
    }

    /// The cursor the grabbed part shows.
    pub fn cursor(&self, orientation: ScrollOrientation) -> CursorStyle {
        part_cursor(self.part, orientation)
    }
}

fn part_cursor(part: ScrollPart, orientation: ScrollOrientation) -> CursorStyle {
    match (part, orientation) {
        (ScrollPart::StartEdge | ScrollPart::EndEdge, ScrollOrientation::Horizontal) => {
            CursorStyle::ResizeLeftRight
        }
        (ScrollPart::StartEdge | ScrollPart::EndEdge, ScrollOrientation::Vertical) => {
            CursorStyle::ResizeUpDown
        }
        _ => CursorStyle::Arrow,
    }
}

/// A bar's colours and thickness, from the theme's surface ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarStyle {
    pub track: Hsla,
    pub thumb: Hsla,
    /// The thumb while it is dragged.
    pub active: Hsla,
    /// Across the bar, in pixels.
    pub thickness: f32,
}

impl ScrollbarStyle {
    /// Track: chrome; thumb: the neutral outline; dragged: the dimmed ink. 12 px at scale 1.
    pub fn themed(theme: &GuiraffeTheme) -> Self {
        let s = theme.surfaces();
        Self {
            track: s.chrome.to_hsla(),
            thumb: s.outline.to_hsla(),
            active: s.dimmed.to_hsla(),
            thickness: 12.0 * theme.scale.max(0.25),
        }
    }
}

/// A bar's interaction state, held by the view that shows it (it outlives a frame).
#[derive(Debug, Clone, Default)]
pub struct ScrollbarState(Rc<Cell<Option<ScrollGrip>>>);

impl ScrollbarState {
    /// The drag in progress, if any.
    pub fn grip(&self) -> Option<ScrollGrip> {
        self.0.get()
    }

    pub fn is_dragging(&self) -> bool {
        self.0.get().is_some()
    }

    /// Drop a drag in progress (the next move does nothing).
    pub fn cancel(&self) {
        self.0.set(None);
    }
}

type OnChange = Rc<dyn Fn((f64, f64), &mut Window, &mut App)>;

/// The scrollbar element. See the [module docs](self).
#[derive(IntoElement)]
pub struct RangeScrollbar {
    id: ElementId,
    state: ScrollbarState,
    orientation: ScrollOrientation,
    content: (f64, f64),
    view: (f64, f64),
    /// `Some(min_span)`: thumb edges zoom.
    zoom: Option<f64>,
    style: Option<ScrollbarStyle>,
    on_change: Option<OnChange>,
    notify: Option<EntityId>,
}

impl RangeScrollbar {
    pub fn new(
        id: impl Into<ElementId>,
        state: &ScrollbarState,
        orientation: ScrollOrientation,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            orientation,
            content: (0.0, 1.0),
            view: (0.0, 1.0),
            zoom: None,
            style: None,
            on_change: None,
            notify: None,
        }
    }

    /// The scrollable extent.
    pub fn content(mut self, lo: f64, hi: f64) -> Self {
        self.content = (lo, hi);
        self
    }

    /// The visible range.
    pub fn view(mut self, start: f64, end: f64) -> Self {
        self.view = (start, end);
        self
    }

    /// Thumb edges drag to zoom, down to a view `min_span` long.
    pub fn zoomable(mut self, min_span: f64) -> Self {
        self.zoom = Some(min_span);
        self
    }

    /// Override the themed colours and thickness.
    pub fn style(mut self, style: ScrollbarStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Called with each new view range (a page, a pan or an edge drag).
    pub fn on_change(mut self, f: impl Fn((f64, f64), &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// The view to re-render when a drag starts or ends (the thumb's colour changes).
    pub fn notify(mut self, view: EntityId) -> Self {
        self.notify = Some(view);
        self
    }
}

impl RenderOnce for RangeScrollbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = self
            .style
            .unwrap_or_else(|| ScrollbarStyle::themed(GuiraffeTheme::global(cx)));
        let Self {
            id,
            state,
            orientation,
            content,
            view,
            zoom,
            on_change,
            notify,
            ..
        } = self;
        let horizontal = orientation == ScrollOrientation::Horizontal;
        let along = move |b: Bounds<Pixels>| {
            if horizontal {
                (
                    f64::from(f32::from(b.origin.x)),
                    f64::from(f32::from(b.size.width)),
                )
            } else {
                (
                    f64::from(f32::from(b.origin.y)),
                    f64::from(f32::from(b.size.height)),
                )
            }
        };
        let thumb_ink = if state.is_dragging() {
            style.active
        } else {
            style.thumb
        };
        let selector = id.clone();
        div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .flex_none()
            .bg(style.track)
            .map(|el| {
                if horizontal {
                    el.h(px(style.thickness)).w_full()
                } else {
                    el.w(px(style.thickness)).h_full()
                }
            })
            .child(
                canvas(
                    |b, window, _| window.insert_hitbox(b, guiraffe_gpui::HitboxBehavior::Normal),
                    move |b, hitbox, window, _| {
                        let (origin, track) = along(b);
                        let geometry = ScrollGeometry::new(content, view, track);
                        let (offset, len) = geometry.thumb();
                        let inset = (style.thickness / 4.).min(3.);
                        let thumb = if horizontal {
                            Bounds::new(
                                b.origin + guiraffe_gpui::point(px(offset as f32), px(inset)),
                                guiraffe_gpui::size(px(len as f32), b.size.height - px(2. * inset)),
                            )
                        } else {
                            Bounds::new(
                                b.origin + guiraffe_gpui::point(px(inset), px(offset as f32)),
                                guiraffe_gpui::size(b.size.width - px(2. * inset), px(len as f32)),
                            )
                        };
                        window.paint_quad(
                            guiraffe_gpui::fill(thumb, thumb_ink).corner_radii(px((style
                                .thickness
                                / 2.
                                - inset)
                                .max(0.))),
                        );
                        // Cursors: the whole window while dragging, else the part hovered.
                        let pointer = window.mouse_position();
                        let pointer =
                            f64::from(f32::from(if horizontal { pointer.x } else { pointer.y }))
                                - origin;
                        match state.grip() {
                            Some(grip) => window.set_window_cursor_style(grip.cursor(orientation)),
                            None => window.set_cursor_style(
                                part_cursor(geometry.part_at(pointer, zoom.is_some()), orientation),
                                &hitbox,
                            ),
                        }
                        let pos = move |p: guiraffe_gpui::Point<Pixels>| {
                            f64::from(f32::from(if horizontal { p.x } else { p.y })) - origin
                        };
                        {
                            let (state, on_change, hitbox) =
                                (state.clone(), on_change.clone(), hitbox.clone());
                            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                                if phase != DispatchPhase::Bubble
                                    || e.button != MouseButton::Left
                                    || !hitbox.is_hovered(window)
                                {
                                    return;
                                }
                                cx.stop_propagation();
                                window.prevent_default();
                                let at = pos(e.position);
                                let part = geometry.part_at(at, zoom.is_some());
                                match geometry.grip(part, at, zoom.unwrap_or(0.0)) {
                                    Some(grip) => {
                                        state.0.set(Some(grip));
                                        if let Some(id) = notify {
                                            cx.notify(id);
                                        }
                                    }
                                    None => {
                                        let next = geometry.page(part);
                                        if next != geometry.view
                                            && let Some(f) = &on_change
                                        {
                                            f(next, window, cx);
                                        }
                                    }
                                }
                            });
                        }
                        {
                            let (state, on_change) = (state.clone(), on_change.clone());
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                                if phase != DispatchPhase::Capture {
                                    return;
                                }
                                let Some(grip) = state.grip() else { return };
                                if e.pressed_button != Some(MouseButton::Left) {
                                    // The release never reached us (it left the window).
                                    state.cancel();
                                    if let Some(id) = notify {
                                        cx.notify(id);
                                    }
                                    return;
                                }
                                cx.stop_propagation();
                                let next = grip.drag_to(pos(e.position));
                                if next != view
                                    && let Some(f) = &on_change
                                {
                                    f(next, window, cx);
                                }
                            });
                        }
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture
                                || e.button != MouseButton::Left
                                || !state.is_dragging()
                            {
                                return;
                            }
                            state.cancel();
                            cx.stop_propagation();
                            if let Some(id) = notify {
                                cx.notify(id);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn thumb_maps_view_over_content() {
        let g = ScrollGeometry::new((0., 100.), (25., 50.), 400.);
        assert_eq!(g.thumb(), (100., 100.));
        // The view past the content widens the bounds; the thumb stays inside.
        let g = ScrollGeometry::new((0., 100.), (90., 140.), 280.);
        assert_eq!(g.bounds(), (0., 140.));
        let (o, l) = g.thumb();
        assert!((o + l - 280.).abs() < 1e-9);
        assert!(ScrollGeometry::new((0., 10.), (-1., 20.), 100.).covers());
        assert_eq!(
            ScrollGeometry::new((0., 10.), (-1., 20.), 100.).thumb(),
            (0., 100.)
        );
    }

    #[test]
    fn short_thumbs_grow_to_the_minimum_and_keep_their_travel() {
        let g = ScrollGeometry::new((0., 1000.), (0., 1.), 200.);
        assert_eq!(g.thumb(), (0., MIN_THUMB));
        let end = ScrollGeometry::new((0., 1000.), (999., 1000.), 200.);
        assert_eq!(end.thumb(), (200. - MIN_THUMB, MIN_THUMB));
        // A track shorter than the minimum: the thumb fills it.
        assert_eq!(
            ScrollGeometry::new((0., 1000.), (0., 1.), 10.).thumb(),
            (0., 10.)
        );
    }

    #[test]
    fn degenerate_input_does_not_panic() {
        let g = ScrollGeometry::new((f64::NAN, f64::INFINITY), (5., 2.), -3.);
        assert_eq!(g.view, (2., 5.));
        assert_eq!(g.track, 0.);
        assert_eq!(g.thumb(), (0., 0.));
        let grip = g.grip(ScrollPart::Thumb, 0., f64::NAN);
        assert_eq!(grip.map(|g| g.drag_to(f64::NAN)), Some((2., 5.)));
        let empty = ScrollGeometry::new((0., 0.), (0., 0.), 100.);
        assert_eq!(empty.thumb(), (0., 100.));
    }

    #[test]
    fn parts_and_edges() {
        let g = ScrollGeometry::new((0., 100.), (25., 50.), 400.);
        assert_eq!(g.part_at(50., true), ScrollPart::Before);
        assert_eq!(g.part_at(250., true), ScrollPart::After);
        assert_eq!(g.part_at(102., true), ScrollPart::StartEdge);
        assert_eq!(g.part_at(198., true), ScrollPart::EndEdge);
        assert_eq!(g.part_at(150., true), ScrollPart::Thumb);
        assert_eq!(g.part_at(102., false), ScrollPart::Thumb);
        // A short thumb is all body.
        let short = ScrollGeometry::new((0., 1000.), (0., 1.), 200.);
        assert_eq!(short.part_at(1., true), ScrollPart::Thumb);
    }

    #[test]
    fn paging_moves_one_view_and_stops_at_the_ends() {
        let g = ScrollGeometry::new((0., 100.), (25., 50.), 400.);
        assert_eq!(g.page(ScrollPart::After), (50., 75.));
        assert_eq!(g.page(ScrollPart::Before), (0., 25.));
        let g = ScrollGeometry::new((0., 100.), (60., 85.), 400.);
        assert_eq!(g.page(ScrollPart::After), (75., 100.));
        assert_eq!(g.page(ScrollPart::Thumb), (60., 85.));
    }

    #[test]
    fn thumb_drag_pans_proportionally_and_clamps() {
        let g = ScrollGeometry::new((0., 100.), (25., 50.), 400.);
        let grip = g.grip(ScrollPart::Thumb, 150., 0.).map(|g| g.drag_to(190.));
        // 300 px of travel over 75 units: 40 px is 10 units.
        assert!(grip.is_some_and(|v| close(v, (35., 60.))));
        let far = g
            .grip(ScrollPart::Thumb, 150., 0.)
            .map(|g| g.drag_to(10_000.));
        assert_eq!(far, Some((75., 100.)));
        let back = g
            .grip(ScrollPart::Thumb, 150., 0.)
            .map(|g| g.drag_to(-10_000.));
        assert_eq!(back, Some((0., 25.)));
        assert!(g.grip(ScrollPart::After, 300., 0.).is_none());
    }

    #[test]
    fn edge_drag_zooms_one_side_with_a_minimum_span() {
        let g = ScrollGeometry::new((0., 100.), (25., 50.), 400.);
        // 4 px per unit along the whole track.
        let start = g.grip(ScrollPart::StartEdge, 100., 1.);
        assert!(start.is_some_and(|s| close(s.drag_to(60.), (15., 50.))));
        assert!(start.is_some_and(|s| close(s.drag_to(1000.), (49., 50.))));
        assert!(start.is_some_and(|s| close(s.drag_to(-1000.), (0., 50.))));
        let end = g.grip(ScrollPart::EndEdge, 200., 1.);
        assert!(end.is_some_and(|s| close(s.drag_to(240.), (25., 60.))));
        assert!(end.is_some_and(|s| close(s.drag_to(-1000.), (25., 26.))));
        assert!(end.is_some_and(|s| close(s.drag_to(1000.), (25., 100.))));
        // A minimum longer than the view keeps the view as it is.
        let tight = g.grip(ScrollPart::EndEdge, 200., 1000.);
        assert!(tight.is_some_and(|s| close(s.drag_to(0.), (25., 50.))));
    }

    #[test]
    fn edge_cursors_follow_orientation() {
        assert_eq!(
            part_cursor(ScrollPart::StartEdge, ScrollOrientation::Horizontal),
            CursorStyle::ResizeLeftRight
        );
        assert_eq!(
            part_cursor(ScrollPart::EndEdge, ScrollOrientation::Vertical),
            CursorStyle::ResizeUpDown
        );
        assert_eq!(
            part_cursor(ScrollPart::Thumb, ScrollOrientation::Vertical),
            CursorStyle::Arrow
        );
    }
}
