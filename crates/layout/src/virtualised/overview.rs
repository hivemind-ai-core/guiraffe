//! An overview of a scrolled area: a miniature, the visible window over it,
//! and drags that scroll.

use super::sync::{ScrollChange, ScrollSync, Source};
use crate::compose::region;
use guiraffe_core::{GuiraffeTheme, Orientation};
use guiraffe_geometry::extent::Scroll;
use guiraffe_gpui::Refineable as _;
use guiraffe_gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, Hsla, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render,
    RenderOnce, StyleRefinement, Styled, Subscription, Window, canvas, div, fill, outline, point,
    size,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

/// What a press on an overview grabbed. Fractions are of the track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grab {
    /// The window, `at` past its start: dragging pans.
    Window { at: f64 },
    /// The window's leading edge: dragging zooms.
    Start,
    /// The window's trailing edge: dragging zooms.
    End,
}

/// Pixels either side of a window edge that grab it for zooming.
const EDGE: f64 = 4.0;

/// What a press at `pos` along a track `len` long grabs, and the offset to
/// jump to first when it lands outside the window (centred on the press).
pub(crate) fn press(scroll: &Scroll, pos: f64, len: f64, zoom: bool) -> (Grab, Option<f64>) {
    let (size, start) = scroll.thumb();
    let (a, b) = (start * len, (start + size) * len);
    if zoom && (pos - a).abs() <= EDGE {
        return (Grab::Start, None);
    }
    if zoom && (pos - b).abs() <= EDGE {
        return (Grab::End, None);
    }
    if pos >= a && pos <= b {
        return (Grab::Window { at: pos - a }, None);
    }
    let jump = scroll.offset_centred_on(pos / len.max(1.0) * scroll.total);
    let mut moved = *scroll;
    moved.to(jump);
    let (_, start) = moved.thumb();
    (
        Grab::Window {
            at: pos - start * len,
        },
        Some(jump),
    )
}

/// The result of dragging `grab` to `pos`: a new offset (pan) or a new
/// visible content span (zoom).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DragTo {
    Offset(f64),
    Span(Range<f64>),
}

pub(crate) fn drag(scroll: &Scroll, grab: Grab, pos: f64, len: f64) -> DragTo {
    let len = len.max(1.0);
    let to_content = |p: f64| (p / len).clamp(0.0, 1.0) * scroll.total;
    let (start, end) = (scroll.offset, scroll.offset + scroll.viewport);
    match grab {
        Grab::Window { at } => DragTo::Offset(scroll.offset_for_thumb((pos - at) / len)),
        Grab::Start => {
            let a = to_content(pos).min(end - 1.0);
            DragTo::Span(a.max(0.0)..end)
        }
        Grab::End => {
            let b = to_content(pos).max(start + 1.0);
            DragTo::Span(start..b)
        }
    }
}

type ZoomFn = Rc<dyn Fn(Range<f64>, &mut Window, &mut App)>;

/// An overview of a scrolled area along one axis (horizontal by default): a
/// caller-painted miniature under the visible window. Drag the window to
/// pan; click outside it to jump there; with [`on_zoom`](Self::on_zoom),
/// drag its edges to zoom.
///
/// The miniature is the caller's (a cached canvas, a `PaintView`); it is
/// laid out once and is not rendered for a scroll. The window is drawn by a
/// small view of its own that re-renders alone when the axis moves.
#[derive(guiraffe_gpui::IntoElement)]
pub struct Overview {
    id: ElementId,
    sync: ScrollSync,
    orientation: Orientation,
    content: Option<AnyElement>,
    zoom: Option<ZoomFn>,
    style: StyleRefinement,
}

impl Overview {
    /// An overview of `scroll`'s axis.
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollSync) -> Self {
        Self {
            id: id.into(),
            sync: scroll.clone(),
            orientation: Orientation::Horizontal,
            content: None,
            zoom: None,
            style: StyleRefinement::default(),
        }
    }

    /// The axis it shows. Default horizontal.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// The miniature, laid out to fill the overview.
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// Drags on the window's edges ask for this visible content span; the
    /// caller zooms (changes the content's size) and scrolls to it.
    pub fn on_zoom(mut self, f: impl Fn(Range<f64>, &mut Window, &mut App) + 'static) -> Self {
        self.zoom = Some(Rc::new(f));
        self
    }
}

impl Styled for Overview {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The window over the miniature.
pub(crate) struct OverviewWindow {
    sync: ScrollSync,
    orientation: Orientation,
    zoom: Option<ZoomFn>,
    grab: Rc<Cell<Option<Grab>>>,
    _scroll: Subscription,
}

impl OverviewWindow {
    fn listen(sync: &ScrollSync, orientation: Orientation, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(sync.entity(), move |this, _, change: &ScrollChange, cx| {
            if change.moved(this.orientation) || change.moved(orientation) {
                cx.notify();
            }
        })
    }
}

fn along(
    orientation: Orientation,
    p: guiraffe_gpui::Point<Pixels>,
    b: Bounds<Pixels>,
) -> (f64, f64) {
    match orientation {
        Orientation::Horizontal => (f64::from(p.x - b.origin.x), f64::from(b.size.width)),
        Orientation::Vertical => (f64::from(p.y - b.origin.y), f64::from(b.size.height)),
    }
}

impl Render for OverviewWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = self.sync.axis(self.orientation, cx);
        let orientation = self.orientation;
        let sync = self.sync.clone();
        let zoom = self.zoom.clone();
        let grab = self.grab.clone();
        let accent = GuiraffeTheme::global(cx).primary_color().to_hsla();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (size_f, start_f) = scroll.thumb();
                let thumb = match orientation {
                    Orientation::Horizontal => Bounds::new(
                        point(
                            bounds.origin.x + bounds.size.width * start_f as f32,
                            bounds.origin.y,
                        ),
                        size(bounds.size.width * size_f as f32, bounds.size.height),
                    ),
                    Orientation::Vertical => Bounds::new(
                        point(
                            bounds.origin.x,
                            bounds.origin.y + bounds.size.height * start_f as f32,
                        ),
                        size(bounds.size.width, bounds.size.height * size_f as f32),
                    ),
                };
                window.paint_quad(fill(thumb, Hsla { a: 0.18, ..accent }));
                window.paint_quad(outline(thumb, accent, guiraffe_gpui::BorderStyle::Solid));

                let down = (sync.clone(), zoom.clone(), grab.clone());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || e.button != MouseButton::Left
                        || !bounds.contains(&e.position)
                    {
                        return;
                    }
                    let (sync, zoom, grab) = &down;
                    let scroll = sync.axis(orientation, cx);
                    let (pos, len) = along(orientation, e.position, bounds);
                    let (g, jump) = press(&scroll, pos, len, zoom.is_some());
                    if let Some(offset) = jump {
                        sync.scroll_axis_to(orientation, offset, Source::Overview, cx);
                    }
                    grab.set(Some(g));
                    let _ = window;
                    cx.stop_propagation();
                });
                let moving = (sync.clone(), zoom.clone(), grab.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    let (sync, zoom, grab) = &moving;
                    let Some(g) = grab.get() else { return };
                    if !phase.bubble() {
                        return;
                    }
                    if e.pressed_button != Some(MouseButton::Left) {
                        grab.set(None);
                        return;
                    }
                    let scroll = sync.axis(orientation, cx);
                    let (pos, len) = along(orientation, e.position, bounds);
                    match drag(&scroll, g, pos, len) {
                        DragTo::Offset(offset) => {
                            sync.scroll_axis_to(orientation, offset, Source::Overview, cx);
                        }
                        DragTo::Span(span) => {
                            if let Some(zoom) = zoom {
                                zoom(span, window, cx);
                            }
                        }
                    }
                });
                let up = grab;
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| up.set(None));
            },
        )
        .size_full()
    }
}

impl RenderOnce for Overview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (sync, orientation, zoom) = (self.sync, self.orientation, self.zoom);
        let view: Entity<OverviewWindow> = window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |state: Option<Entity<OverviewWindow>>, _| {
                let view = match state {
                    Some(view) => {
                        view.update(cx, |v, cx| {
                            if v.sync.entity() != sync.entity() || v.orientation != orientation {
                                v._scroll = OverviewWindow::listen(&sync, orientation, cx);
                                v.sync = sync.clone();
                                v.orientation = orientation;
                                cx.notify();
                            }
                            v.zoom = zoom.clone();
                        });
                        view
                    }
                    None => cx.new(|cx| OverviewWindow {
                        _scroll: OverviewWindow::listen(&sync, orientation, cx),
                        sync: sync.clone(),
                        orientation,
                        zoom: zoom.clone(),
                        grab: Rc::new(Cell::new(None)),
                    }),
                };
                (view.clone(), view)
            })
        });
        let mut root = div().relative().size_full();
        root.style().refine(&self.style);
        if let Some(content) = self.content {
            root = root.child(content);
        }
        root.child(region(&view).absolute().top_0().left_0().size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll() -> Scroll {
        Scroll {
            offset: 250.0,
            viewport: 250.0,
            total: 1000.0,
        }
    }

    #[test]
    fn a_press_in_the_window_grabs_it_to_pan() {
        // Track 100 px: the window spans 25..50.
        assert_eq!(
            press(&scroll(), 30.0, 100.0, false),
            (Grab::Window { at: 5.0 }, None)
        );
        assert_eq!(
            drag(&scroll(), Grab::Window { at: 5.0 }, 55.0, 100.0),
            DragTo::Offset(500.0)
        );
    }

    #[test]
    fn a_press_outside_jumps_centred_there_then_pans() {
        let (grab, jump) = press(&scroll(), 80.0, 100.0, false);
        assert_eq!(jump, Some(675.0));
        assert!(matches!(grab, Grab::Window { at } if (at - 12.5).abs() < 1e-9));
    }

    #[test]
    fn edges_zoom_only_when_asked() {
        assert_eq!(press(&scroll(), 25.0, 100.0, true).0, Grab::Start);
        assert_eq!(press(&scroll(), 51.0, 100.0, true).0, Grab::End);
        assert!(matches!(
            press(&scroll(), 25.0, 100.0, false).0,
            Grab::Window { .. }
        ));
        assert_eq!(
            drag(&scroll(), Grab::Start, 10.0, 100.0),
            DragTo::Span(100.0..500.0)
        );
        assert_eq!(
            drag(&scroll(), Grab::End, 90.0, 100.0),
            DragTo::Span(250.0..900.0)
        );
        // An edge cannot cross the other.
        assert_eq!(
            drag(&scroll(), Grab::End, 0.0, 100.0),
            DragTo::Span(250.0..251.0)
        );
    }
}
