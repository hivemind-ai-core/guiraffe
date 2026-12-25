//! Issue 280: a popover anchored to a point (Popover::anchor_point) with no trigger element,
//! controlled by `open` / `on_open_change`: it opens at the point, closes on Escape or a press
//! outside, and returns focus to what had it.
use guiraffe_components::kit::popover::Popover;
use guiraffe_gpui::{
    Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestAppContext, TestSupportExt, VisualTestContext, Window, div, point,
    prelude::FluentBuilder as _, px, size, test::TestWindowExt,
};

struct Host {
    open: bool,
    closes: usize,
    field: FocusHandle,
    /// A second focus target, rendered when set.
    other: Option<FocusHandle>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = cx.weak_entity();
        div()
            .size_full()
            .when_some(self.other.clone(), |d, other| {
                d.child(
                    div()
                        .id("other")
                        .track_focus(&other)
                        .absolute()
                        .top(px(300.))
                        .w(px(20.))
                        .h(px(20.)),
                )
            })
            .child(
                div()
                    .id("field")
                    .test_support()
                    .track_focus(&self.field)
                    .w(px(20.))
                    .h(px(20.)),
            )
            .child(
                div()
                    .id("area")
                    .relative()
                    .left(px(100.))
                    .w(px(200.))
                    .h(px(100.))
                    .when(self.open, |d| {
                        d.child(
                            Popover::new("at-point")
                                .anchor_point(point(px(40.), px(30.)))
                                .offset(px(0.))
                                .appearance(false)
                                .open(true)
                                .on_open_change(move |open, _, cx| {
                                    if !*open {
                                        host.update(cx, |h, cx| {
                                            h.open = false;
                                            h.closes += 1;
                                            cx.notify();
                                        })
                                        .ok();
                                    }
                                })
                                .content(|_, _, _| {
                                    div()
                                        .id("point-content")
                                        .test_support()
                                        .w(px(80.))
                                        .h(px(40.))
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id("outside")
                    .test_support()
                    .absolute()
                    .top(px(400.))
                    .left(px(400.))
                    .w(px(30.))
                    .h(px(30.)),
            )
    }
}

fn mount(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
    mount_initial(cx, false)
}

fn mount_initial(cx: &mut TestAppContext, open: bool) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let (host, vcx) = cx.add_window_view(|_, cx| Host {
        open,
        closes: 0,
        field: cx.focus_handle(),
        other: None,
    });
    vcx.simulate_resize(size(px(600.), px(500.)));
    vcx.run_until_parked();
    (host, vcx)
}

fn open_at_point(host: &Entity<Host>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        let field = host.read(cx).field.clone();
        field.focus(window, cx);
        host.update(cx, |h, cx| {
            h.open = true;
            cx.notify();
        });
    });
    vcx.run_until_parked();
}

fn shown(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("point-content").is_some()
    })
}

#[guiraffe_gpui::test]
fn initially_open_takes_focus_and_dismisses(cx: &mut TestAppContext) {
    let (host, vcx) = mount_initial(cx, true);
    assert!(shown(vcx));
    assert!(vcx.update(|window, cx| window.focused(cx).is_some()));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!shown(vcx));
    assert_eq!(vcx.update(|_, cx| host.read(cx).closes), 1);
}

#[guiraffe_gpui::test]
fn opens_at_the_point_and_escape_returns_focus(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx);
    open_at_point(&host, vcx);
    assert!(shown(vcx));
    let bounds = vcx.update(|window, _| window.find("point-content").bounds());
    assert_eq!(
        bounds.origin,
        point(px(140.), px(50.)),
        "(40, 30) in the area at (100, 20)"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!shown(vcx));
    let (focused, closes) =
        vcx.update(|window, cx| (host.read(cx).field.is_focused(window), host.read(cx).closes));
    assert!(focused, "focus returns to the field");
    assert_eq!(closes, 1);
}

#[guiraffe_gpui::test]
fn a_press_outside_closes_it(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx);
    open_at_point(&host, vcx);
    vcx.update(|window, cx| window.click("point-content", cx));
    vcx.run_until_parked();
    assert!(shown(vcx), "a press inside keeps it");
    vcx.update(|window, cx| window.click("outside", cx));
    vcx.run_until_parked();
    assert!(!shown(vcx));
    assert_eq!(vcx.update(|_, cx| host.read(cx).closes), 1);
}

/// Issue 284: a controlled popover rendered only while open. The host closes it by no longer
/// rendering it: focus still returns, the overlay stack empties, and it opens again.
#[guiraffe_gpui::test]
fn a_controlled_popover_closed_by_unmounting_cleans_up_and_reopens(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx);
    for round in 0..2 {
        open_at_point(&host, vcx);
        assert!(shown(vcx), "round {round}: opens");
        let inside = vcx.update(|window, cx| !host.read(cx).field.is_focused(window));
        assert!(inside, "round {round}: the popover took focus");
        vcx.update(|_, cx| {
            host.update(cx, |h, cx| {
                h.open = false;
                cx.notify();
            })
        });
        vcx.run_until_parked();
        assert!(!shown(vcx), "round {round}: unmounted");
        let (focused, overlays) = vcx.update(|window, cx| {
            window.render_frame(cx);
            (
                host.read(cx).field.is_focused(window),
                guiraffe_components::kit::base::OverlayNode::surfaces(window, cx).len(),
            )
        });
        assert!(focused, "round {round}: focus returns to the field");
        assert_eq!(overlays, 0, "round {round}: no overlay left open");
    }
    assert_eq!(
        vcx.update(|_, cx| host.read(cx).closes),
        0,
        "the host closed it: on_open_change is not called back"
    );
}

/// Issue 284 review: a host that moves focus elsewhere and unmounts the popover in the same
/// update (Enter commits and moves on) keeps focus where it put it.
#[guiraffe_gpui::test]
fn unmounting_after_the_host_moved_focus_keeps_the_hosts_focus(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx);
    let elsewhere = vcx.update(|_, cx| cx.focus_handle());
    vcx.update(|_, cx| {
        let e = elsewhere.clone();
        host.update(cx, |h, _| h.other = Some(e));
    });
    open_at_point(&host, vcx);
    assert!(shown(vcx));
    vcx.update(|window, cx| {
        elsewhere.focus(window, cx);
        host.update(cx, |h, cx| {
            h.open = false;
            cx.notify();
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(!shown(vcx));
    let (theirs, field) = vcx.update(|window, cx| {
        (
            elsewhere.is_focused(window),
            host.read(cx).field.is_focused(window),
        )
    });
    assert!(theirs, "focus stays where the host put it");
    assert!(!field);
}
