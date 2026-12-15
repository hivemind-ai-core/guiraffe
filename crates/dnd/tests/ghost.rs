//! Drag ghosts and Escape (#173): a ghosted drag re-renders the source with its status chip,
//! and Escape cancels any GPUI drag, a plain `on_drag` included.

use std::{cell::Cell, rc::Rc};

use guiraffe_dnd::{DragSource, GhostStatus, GhostStyle, GhostTone};
use guiraffe_gpui::{
    AppContext, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, TestAppContext, TestSupportExt, VisualTestContext, Window,
    div, point, px, test::TestWindowExt,
};

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Host {
    status: GhostStatus,
    renders: Rc<Cell<usize>>,
    statuses: Rc<Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let renders = self.renders.clone();
        let statuses = self.statuses.clone();
        let status = self.status.clone();
        let source = DragSource::new(7_u32).attach_ghost(
            div().id("source").test_support().size(px(80.)),
            self.status.clone(),
            GhostStyle::default(),
            move |payload, _, _| {
                renders.set(renders.get() + 1);
                if status.get().is_some() {
                    statuses.set(statuses.get() + 1);
                }
                div()
                    .w(px(80.))
                    .h(px(40.))
                    .child(format!("Module {payload}"))
                    .into_any_element()
            },
        );
        div().size_full().flex().gap_4().child(source).child(
            div()
                .id("plain")
                .test_support()
                .size(px(40.))
                .on_drag(5_u8, |_, _, _, cx| cx.new(|_| Empty)),
        )
    }
}

fn open(cx: &mut TestAppContext) -> (guiraffe_gpui::Entity<Host>, &mut VisualTestContext) {
    cx.update(guiraffe_dnd::init);
    let (host, vcx) = cx.add_window_view(|_, _| Host {
        status: GhostStatus::new(),
        renders: Rc::default(),
        statuses: Rc::default(),
    });
    vcx.run_until_parked();
    (host, vcx)
}

fn start_drag(vcx: &mut VisualTestContext, id: &'static str) {
    let from = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    });
    vcx.simulate_mouse_move(from, None, Default::default());
    vcx.simulate_mouse_down(from, MouseButton::Left, Default::default());
    vcx.simulate_mouse_move(
        from + point(px(20.), px(6.)),
        Some(MouseButton::Left),
        Default::default(),
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

#[guiraffe_gpui::test]
fn a_ghost_re_renders_the_source_with_its_status_and_escape_cancels(cx: &mut TestAppContext) {
    let (host, vcx) = open(cx);
    start_drag(vcx, "source");
    assert!(vcx.update(|_, cx| cx.has_active_drag()));
    let (renders, statuses, status) = vcx.update(|_, cx| {
        let host = host.read(cx);
        (
            host.renders.clone(),
            host.statuses.clone(),
            host.status.clone(),
        )
    });
    assert!(renders.get() > 0, "the ghost drew the source element");
    assert_eq!(statuses.get(), 0);

    // A drop target sets the status; the ghost shows it on its next frame.
    status.set("Blocked: feedback loop", GhostTone::Blocked);
    vcx.simulate_mouse_move(
        point(px(70.), px(30.)),
        Some(MouseButton::Left),
        Default::default(),
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(statuses.get() > 0, "the ghost re-rendered with the status");

    vcx.simulate_keystrokes("escape");
    assert!(
        !vcx.update(|_, cx| cx.has_active_drag()),
        "Escape cancelled the drag"
    );
}

#[guiraffe_gpui::test]
fn escape_cancels_a_plain_gpui_drag(cx: &mut TestAppContext) {
    let (_, vcx) = open(cx);
    start_drag(vcx, "plain");
    assert!(vcx.update(|_, cx| cx.has_active_drag()));
    vcx.simulate_keystrokes("escape");
    assert!(!vcx.update(|_, cx| cx.has_active_drag()));
}
