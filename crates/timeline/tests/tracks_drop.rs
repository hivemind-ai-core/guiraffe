//! `TracksView` accepting `guiraffe_dnd` payloads from another view: a ghost clip at the
//! snapped drop position, the host's drop filter, and a clean end on drop, leave and Escape.
use std::{cell::RefCell, rc::Rc};

use guiraffe_dnd::DragSource;
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Point,
    Render, Styled, TestAppContext, TestSupportExt, VisualTestContext, Window, div, point, px,
    size,
};

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{
    ExternalDropPreview, Track, TracksView,
    tracks_model::{SetView, TrackId, TrackRow, TracksModel, ViewRange, tracks_store},
};

/// A browser row's payload: a sample of this many seconds.
struct Sample(f64);

struct Root(Entity<TracksView>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(DragSource::new(Sample(1.5)).attach(
                div().id("sample").test_support().h(px(30.)).w(px(200.)),
                |_, _, cx| cx.new(|_| Ghost),
            ))
            .child(div().flex_1().child(self.0.clone()))
    }
}

struct Ghost;
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(10.))
    }
}

type Dropped = Rc<RefCell<Vec<(TrackId, f64, f64)>>>;

fn mount(cx: &mut TestAppContext) -> (Entity<TracksView>, Dropped, &mut VisualTestContext) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_core::apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
        guiraffe_dnd::init(cx);
    });
    let dropped: Dropped = Rc::default();
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let rows = vec![
            TrackRow::new(100, "Drums", Track::default()).with_height(40.),
            TrackRow::new(101, "Bus", Track::default()).with_height(60.),
        ];
        let store = tracks_store(TracksModel::new(rows), 50, cx);
        store.dispatch_now(
            SetView(ViewRange {
                start: 0.0,
                scale: 0.01,
            }),
            cx,
        );
        let view = TracksView::with_store(store, TimeFormat::Seconds, 10.0, cx);
        let log = dropped.clone();
        view.update(cx, |v, cx| {
            v.set_snap(guiraffe_geometry::snap::Snap::every(0.5));
            // The bus track takes no samples.
            v.set_external_drop::<Sample>(
                |sample, at, _| (at.track != TrackId(101)).then_some(sample.0),
                move |_, at, length, _, _| log.borrow_mut().push((at.track, at.start, length)),
                cx,
            );
        });
        parts = Some(view.clone());
        Root(view)
    });
    vcx.simulate_resize(size(px(1140.), px(260.)));
    vcx.run_until_parked();
    (parts.expect("mounted"), dropped, vcx)
}

/// Window point at time `t`, `y` pixels into the rows.
fn at(view: &Entity<TracksView>, vcx: &mut VisualTestContext, t: f64, y: f32) -> Point<Pixels> {
    vcx.update(|_, cx| {
        let v = view.read(cx);
        v.body_bounds().origin + point(px(v.axis().x(t) as f32), px(y))
    })
}

fn start_drag(vcx: &mut VisualTestContext) {
    let from = vcx.update(|window, _| {
        use guiraffe_gpui::test::TestWindowExt;
        window.find("sample").bounds().center()
    });
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        from + point(px(10.), px(0.)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
}

fn hover(vcx: &mut VisualTestContext, p: Point<Pixels>) {
    vcx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::default());
    vcx.run_until_parked();
}

fn preview(view: &Entity<TracksView>, vcx: &mut VisualTestContext) -> Option<ExternalDropPreview> {
    vcx.update(|_, cx| view.read(cx).external_drop_preview())
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn an_external_payload_shows_a_snapped_ghost_and_drops_through_the_filter(cx: &mut TestAppContext) {
    let (view, dropped, vcx) = mount(cx);
    start_drag(vcx);
    let over_drums = at(&view, vcx, 2.2, 20.);
    hover(vcx, over_drums);
    let ghost = preview(&view, vcx).expect("over the drums");
    assert_eq!(
        (ghost.at.track, ghost.at.row, ghost.at.start, ghost.length),
        (TrackId(100), 0, 2.0, Some(1.5))
    );
    assert!((ghost.at.time - 2.2).abs() < 0.02, "{ghost:?}");
    // The bus refuses: no ghost, but the preview says where and why.
    let over_bus = at(&view, vcx, 2.2, 70.);
    hover(vcx, over_bus);
    let refused = preview(&view, vcx).expect("over the bus");
    assert_eq!((refused.at.track, refused.length), (TrackId(101), None));
    // Off the lanes the hover ends.
    let outside = at(&view, vcx, 2.2, -50.);
    hover(vcx, outside);
    assert_eq!(preview(&view, vcx), None);

    let drop_at = at(&view, vcx, 4.1, 20.);
    hover(vcx, drop_at);
    vcx.simulate_mouse_up(drop_at, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(*dropped.borrow(), [(TrackId(100), 4.0, 1.5)]);
    assert_eq!(preview(&view, vcx), None);

    // A drop on the refused track adds nothing.
    start_drag(vcx);
    hover(vcx, over_bus);
    vcx.simulate_mouse_up(over_bus, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(dropped.borrow().len(), 1);
    assert_eq!(preview(&view, vcx), None);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn escape_over_the_lanes_clears_the_ghost(cx: &mut TestAppContext) {
    let (view, dropped, vcx) = mount(cx);
    start_drag(vcx);
    let over = at(&view, vcx, 3.0, 20.);
    hover(vcx, over);
    assert!(preview(&view, vcx).is_some());
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(preview(&view, vcx), None);
    assert!(dropped.borrow().is_empty());
    // Clearing the drop stops the lanes accepting payloads.
    view.update(vcx, |v, cx| v.clear_external_drop(cx));
    start_drag(vcx);
    hover(vcx, over);
    assert_eq!(preview(&view, vcx), None);
}
