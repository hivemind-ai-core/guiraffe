//! A wheel handler inside `overflow_y_scrollbar` gets the event first, as it does inside
//! plain `overflow_y_scroll`, and the wrapped element keeps its id (issue 206).
use std::{cell::Cell, rc::Rc};

use guiraffe_components::kit::scroll::ScrollableElement;
use guiraffe_gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement, Styled, TestAppContext, TestSupportExt, VisualTestContext, Window,
    div, point, px, test::TestWindowExt,
};

struct Body {
    scrollbar: bool,
    hits: Rc<Cell<usize>>,
}

impl Render for Body {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hits = self.hits.clone();
        let ring = div()
            .id("ring")
            .h(px(40.))
            .flex_shrink_0()
            .on_scroll(move |_, _, cx| {
                hits.set(hits.get() + 1);
                cx.stop_propagation();
            });
        let body = div()
            .id("gen-body")
            .test_support()
            .w(px(100.))
            .h(px(100.))
            .flex()
            .flex_col()
            .child(ring)
            .child(div().id("row").test_support().h(px(50.)).flex_shrink_0())
            .children((0..3).map(|_| div().h(px(50.)).flex_shrink_0()));
        if self.scrollbar {
            body.overflow_y_scrollbar().into_any_element()
        } else {
            body.overflow_y_scroll().into_any_element()
        }
    }
}

/// Wheels once over the ring; returns how often its handler ran and whether
/// the window still finds the body by its own id.
fn wheel_on_ring(cx: &mut TestAppContext, scrollbar: bool) -> (usize, bool) {
    cx.update(guiraffe_components::init);
    let hits = Rc::new(Cell::new(0));
    let view_hits = hits.clone();
    let (_, vcx) = cx.add_window_view(move |_, _| Body {
        scrollbar,
        hits: view_hits,
    });
    let vcx: &mut VisualTestContext = vcx;
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.simulate_event(ScrollEvent {
        position: point(px(20.), px(20.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
        ..Default::default()
    });
    let found = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("gen-body").is_some()
    });
    (hits.get(), found)
}

#[guiraffe_gpui::test]
fn plain_overflow_scroll_delivers_the_wheel_to_a_descendant(cx: &mut TestAppContext) {
    assert_eq!(wheel_on_ring(cx, false).0, 1);
}

#[guiraffe_gpui::test]
fn overflow_y_scrollbar_delivers_the_wheel_to_a_descendant(cx: &mut TestAppContext) {
    assert_eq!(wheel_on_ring(cx, true).0, 1);
}

#[guiraffe_gpui::test]
fn overflow_y_scrollbar_keeps_the_element_id(cx: &mut TestAppContext) {
    assert!(wheel_on_ring(cx, true).1);
}

/// Wheeling over plain content scrolls the area by the delta once: the inner
/// area and the bounce around it do not both apply it.
#[guiraffe_gpui::test]
fn overflow_y_scrollbar_scrolls_once_per_wheel(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| Body {
        scrollbar: true,
        hits: Rc::default(),
    });
    let vcx: &mut VisualTestContext = vcx;
    let before = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.find("row").bounds().origin.y
    });
    vcx.simulate_event(ScrollEvent {
        position: point(px(20.), px(60.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
        ..Default::default()
    });
    let after = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.find("row").bounds().origin.y
    });
    assert_eq!(before - after, px(10.));
}
