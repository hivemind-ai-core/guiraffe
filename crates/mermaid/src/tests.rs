//! GPUI interaction tests for [`MermaidView`](crate::MermaidView).

use std::time::Duration;

use guiraffe_gpui::test::TestWindowExt;
use guiraffe_gpui::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use crate::{host::Host, view::Status};

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Host>) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(900.0), px(700.0)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| cx.new(Host::new),
        )
        .expect("window opens")
    })
}

#[track_caller]
fn expect_ready(state: &crate::MermaidViewState) {
    assert_eq!(
        state.status(),
        &Status::Ready,
        "not ready: {:?}",
        state.status()
    );
}

fn settle(cx: &mut TestAppContext) {
    cx.executor().run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.executor().run_until_parked();
}

#[guiraffe_gpui::test]
fn a_flowchart_renders_to_a_visible_image(cx: &mut TestAppContext) {
    let (handle, host) = open(cx);
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        expect_ready(state.read(cx));
        let image = state.read(cx).image().expect("image");
        assert!(image.image.size(0).width.0 > 1);
        assert!(image.image.size(0).height.0 > 1);
        assert!(state.read(cx).svg().expect("svg").contains("<text"));
    });
    // The element really lays out and paints.
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("frame renders");
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        let (width, height) = state.read(cx).viewport().bounds();
        assert!(
            width > 800. && height > 500.,
            "diagram body must fill the host, got {width} x {height}"
        );
    });
}

#[guiraffe_gpui::test]
fn an_invalid_diagram_shows_its_error_and_recovers_when_fixed(cx: &mut TestAppContext) {
    let (handle, host) = open(cx);
    settle(cx);
    cx.update(|cx| {
        host.update(cx, |host, cx| host.set_source("notADiagram\n  ???", cx));
    });
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        assert!(matches!(state.read(cx).status(), Status::Failed(_)));
        assert!(state.read(cx).image().is_none());
    });
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("error frame renders");

    cx.update(|cx| {
        host.update(cx, |host, cx| {
            host.set_source("flowchart LR\n  A --> B", cx)
        });
    });
    settle(cx);
    cx.update(|cx| {
        expect_ready(host.read(cx).diagram.read(cx));
    });
}

#[guiraffe_gpui::test]
fn rapid_source_changes_publish_only_the_final_revision(cx: &mut TestAppContext) {
    let (_, host) = open(cx);
    settle(cx);
    cx.update(|cx| {
        host.update(cx, |host, cx| {
            for label in ["First", "Second", "Final"] {
                host.set_source(format!("flowchart LR\n  Start --> {label}"), cx);
            }
        });
    });
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        expect_ready(state.read(cx));
        let svg = state.read(cx).svg().expect("svg");
        assert!(svg.contains("Final"), "published the last source");
        assert!(!svg.contains("Second"));
    });
}

#[guiraffe_gpui::test]
fn zoom_buttons_change_scale_and_fit_restores_the_whole_diagram(cx: &mut TestAppContext) {
    let (handle, host) = open(cx);
    settle(cx);
    let (fitted, zoomed) = cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        let fitted = state.read(cx).viewport().zoom();
        state.update(cx, |state, cx| state.zoom_in(cx));
        (fitted, state.read(cx).viewport().zoom())
    });
    assert!(zoomed > fitted);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("zoomed frame renders");

    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        state.update(cx, |state, cx| state.fit(cx));
        assert_eq!(state.read(cx).viewport().zoom(), fitted);
    });
}

#[guiraffe_gpui::test]
fn wheel_scrolling_over_the_view_zooms(cx: &mut TestAppContext) {
    let (handle, host) = open(cx);
    settle(cx);
    let before = cx.update(|cx| host.read(cx).diagram.read(cx).viewport().zoom());
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("frame renders");
    cx.update_window(handle, |_, window, cx| {
        window.scroll(
            "diagram",
            guiraffe_gpui::ScrollDelta::Lines(Point::new(0.0, 2.0)),
            cx,
        );
    })
    .expect("scroll dispatches");
    let after = cx.update(|cx| host.read(cx).diagram.read(cx).viewport().zoom());
    assert!(after > before, "{before} -> {after}");
}

#[guiraffe_gpui::test]
fn double_click_fits_a_panned_diagram(cx: &mut TestAppContext) {
    let (handle, host) = open(cx);
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        state.update(cx, |state, cx| {
            state.zoom_in(cx);
            state.zoom_in(cx);
        });
    });
    let zoomed = cx.update(|cx| host.read(cx).diagram.read(cx).viewport().zoom());
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("frame renders");
    cx.update_window(handle, |_, window, cx| window.double_click("diagram", cx))
        .expect("double click dispatches");
    let after = cx.update(|cx| host.read(cx).diagram.read(cx).viewport().zoom());
    assert!(after < zoomed, "double click fits: {zoomed} -> {after}");
    assert!(cx.update(|cx| host.read(cx).diagram.read(cx).viewport().auto_fit()));
}

#[guiraffe_gpui::test]
fn a_theme_change_redraws_the_diagram_in_the_new_palette(cx: &mut TestAppContext) {
    let (_, host) = open(cx);
    settle(cx);
    let light = cx.update(|cx| {
        host.read(cx)
            .diagram
            .read(cx)
            .svg()
            .expect("svg")
            .to_owned()
    });
    cx.update(|cx| guiraffe_core::set_scheme(guiraffe_core::Scheme::Dark, cx));
    cx.update(|cx| host.update(cx, Host::request_redraw));
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        expect_ready(state.read(cx));
        let dark = state.read(cx).svg().expect("svg");
        assert_ne!(light, dark, "the theme changed the drawing");
    });
}

#[guiraffe_gpui::test]
fn zooming_in_rerasterizes_sharp_once_zooming_settles(cx: &mut TestAppContext) {
    let (_handle, host) = open(cx);
    settle(cx);
    let px_width = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let state = host.read(cx).diagram.clone();
            let s = state.read(cx);
            (
                s.image().map(|i| i.image.size(0).width.0).unwrap_or(0),
                s.viewport().natural().0,
            )
        })
    };
    let (before, natural_before) = px_width(cx);
    let current_image = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let state = host.read(cx).diagram.read(cx);
            state.image().expect("paintable image").clone()
        })
    };
    let original = current_image(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        state.update(cx, |s, cx| {
            s.reset_zoom(cx);
            for _ in 0..4 {
                s.zoom_in(cx);
            }
        });
        assert!(state.read(cx).viewport().zoom() > 1.5);
    });
    // Before the settle delay: still the old raster (scaled), no work per wheel tick.
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.executor().run_until_parked();
    assert_eq!(px_width(cx).0, before, "no re-raster while zooming");
    assert!(std::sync::Arc::ptr_eq(
        &original.image,
        &current_image(cx).image
    ));
    settle(cx);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.executor().run_until_parked();
    let (after, natural_after) = px_width(cx);
    assert!(std::sync::Arc::ptr_eq(
        &original.svg,
        &current_image(cx).svg
    ));
    assert!(
        after > before * 3 / 2,
        "denser raster after zoom: {before} -> {after}"
    );
    assert_eq!(
        natural_after, natural_before,
        "logical size is zoom-independent (no feedback)"
    );
}

#[guiraffe_gpui::test]
fn returning_to_the_published_raster_size_cancels_pending_zoom_work(cx: &mut TestAppContext) {
    let (_handle, host) = open(cx);
    settle(cx);
    cx.update(|cx| {
        let state = host.read(cx).diagram.clone();
        state.update(cx, |s, cx| {
            expect_ready(s);
            // Expand enough to exceed the density of the initial raster.
            s.reset_zoom(cx);
            s.zoom_in(cx);
            assert!(s.has_pending_zoom_refresh());
            // An unchanged pixel size can use the published image directly.
            s.reset_zoom(cx);
            assert!(!s.has_pending_zoom_refresh());
        });
    });
}
