use crate::common;
use guiraffe_components::button::Button;
use guiraffe_components::kit::Sizable as _;
use guiraffe_components::{
    input::{Input, InputState},
    kit::Root,
};
use guiraffe_gpui::test::{TestAppContextExt, TestWindowExt};
use guiraffe_gpui::{
    AppContext, Bounds, Context, Entity, Focusable, TestAppContext, Window, div, point, prelude::*,
    px, size,
};
use guiraffe_overlays::{
    Drawer, ModalAction, ModalClose, ModalFooter, OverlayHost,
    stack::Policy,
    toast::{Toast, ToastId},
};
use std::time::Duration;

/// The first modal a window opens: its host, and the surface inside.
const DIALOG: (&str, u64) = ("dialog", 1);
const SURFACE: (&str, u64) = ("managed-dialog-surface", 1);

struct Workspace {
    saved: Entity<InputState>,
    draft: Entity<InputState>,
}
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft.clone();
        let saved = self.saved.clone();
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(Input::new(&self.saved).id("name"))
            .child(
                Button::new("edit")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Edit…")
                    .on_click(move |_, window, cx| {
                        let draft = draft.clone();
                        let saved = saved.clone();
                        OverlayHost::open(window, cx, Policy::default(), move |dialog, _, _| {
                            let draft = draft.clone();
                            let saved = saved.clone();
                            dialog
                                .title("Edit profile")
                                .child(Input::new(&draft).id("name"))
                                .footer(ModalFooter::new().child(
                                    ModalAction::new().child(Button::new("ok").label("Save")),
                                ))
                                .on_ok(move |_, window, cx| {
                                    if draft.read(cx).value().is_empty() {
                                        return false;
                                    }
                                    let value = draft.read(cx).value();
                                    saved
                                        .update(cx, |input, cx| input.set_value(value, window, cx));
                                    let mut toast = Toast::new(ToastId(1), "Profile saved");
                                    toast.auto_close = None;
                                    OverlayHost::notify(window, cx, toast).expect("toast");
                                    true
                                })
                        })
                        .expect("modal");
                    }),
            )
            .child(
                Button::new("inspect")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Inspect…")
                    .on_click(|_, window, cx| {
                        Drawer::new()
                            .open(window, cx, |panel, _, _| {
                                panel.title("Inspector").child("Details")
                            })
                            .expect("drawer");
                    }),
            )
            .child(
                Button::new("notify")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Notify")
                    .on_click(|_, window, cx| {
                        let host = OverlayHost::entity(window, cx).expect("host");
                        let id = ToastId(host.read(cx).toasts().visible().len() as u64);
                        OverlayHost::notify(window, cx, Toast::new(id, "Updated")).expect("toast");
                    }),
            )
    }
}

#[guiraffe_gpui::test]
async fn dialog_validates_scoped_input_saves_and_dismisses_notification(cx: &mut TestAppContext) {
    cx.update(|cx| {
        guiraffe_overlays::init(cx);
        // Validation and scoped input should not depend on animation progress.
        cx.set_reduce_motion(true);
    });
    let (handle, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
        let view = cx.new(|cx| Workspace {
            saved: cx.new(|cx| InputState::new(window, cx)),
            draft: cx.new(|cx| InputState::new(window, cx)),
        });
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("name", cx);
        window.click("edit", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        let dialog = window.find(SURFACE).bounds();
        assert!(dialog.left() >= px(0.) && dialog.right() <= window.viewport_size().width);
        assert!(dialog.top() >= px(0.) && dialog.bottom() <= window.viewport_size().height);
        window.within(DIALOG).click("ok", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("notification").is_none());
        assert!(
            window.find(DIALOG).visible(),
            "empty input must prevent confirmation"
        );
        window.within(DIALOG).click("name", cx);
        window.within(DIALOG).input("Ada 中文", cx);
        assert_eq!(window.within(DIALOG).find("name").value(), Some("Ada 中文"));
        window.within(DIALOG).click("ok", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_none() && window.try_find("notification").is_some()
    })
    .await;
    // Toast entrance (400 ms) runs on the test clock.
    cx.executor().advance_clock(Duration::from_millis(410));
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("name").value(), Some("Ada 中文"));
        assert!(window.find("notification").visible());
        window.hover("notification", cx);
        window.within("notification").click("close", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("notification").is_none()
    })
    .await;
}

#[guiraffe_gpui::test]
async fn find_all_counts_stacked_notifications(cx: &mut TestAppContext) {
    cx.update(guiraffe_overlays::init);
    let (handle, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
        cx.new(|cx| Workspace {
            saved: cx.new(|cx| InputState::new(window, cx)),
            draft: cx.new(|cx| InputState::new(window, cx)),
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("notify", cx);
        window.click("notify", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.find_all("notification").len() == 2
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        let toasts = window.find_all("notification");
        assert_ne!(toasts[0].path(), toasts[1].path());
    })
    .unwrap();
}

#[guiraffe_gpui::test]
async fn escape_dismisses_dialog_and_sheet_and_restores_focus(cx: &mut TestAppContext) {
    cx.update(guiraffe_overlays::init);
    let (handle, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
        let view = cx.new(|cx| Workspace {
            saved: cx.new(|cx| InputState::new(window, cx)),
            draft: cx.new(|cx| InputState::new(window, cx)),
        });
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("name", cx);
        window.click("edit", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("escape", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_none() && window.find("name").focused() == Some(true)
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("name").focused(), Some(true));
        window.click("inspect", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("sheet-content").is_some()
    })
    .await;
    // GPUI Animation runs on the test clock; advance it past
    // the 150 ms entrance before asserting the final geometry.
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let sheet = window.find("sheet-content").bounds();
        assert!(
            sheet.size.width > px(0.) && sheet.right() <= window.viewport_size().width,
            "{sheet:?}"
        );
        window.press("escape", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("sheet").is_none() && window.try_find("sheet-content").is_none()
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        assert_eq!(window.find("name").focused(), Some(true));
    })
    .unwrap();
}

#[guiraffe_gpui::test]
async fn sheet_and_notifications_stay_in_the_fully_visible_area(cx: &mut TestAppContext) {
    cx.update(guiraffe_overlays::init);
    let (handle, _) = common::open_window(cx, Some(size(px(400.), px(800.))), |window, cx| {
        cx.new(|cx| Workspace {
            saved: cx.new(|cx| InputState::new(window, cx)),
            draft: cx.new(|cx| InputState::new(window, cx)),
        })
    });
    // As on a phone: a status bar above, the on-screen keyboard below.
    let visible = Bounds::new(point(px(0.), px(40.)), size(px(400.), px(500.)));
    cx.simulate_window_visual_viewport_change(handle.into(), visible);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.fully_visible_bounds(), visible);
        window.click("notify", cx);
        window.click("inspect", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("sheet-content").is_some() && window.try_find("notification").is_some()
    })
    .await;
    // Let the sheet's 150 ms entrance finish (see above).
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let sheet = window.find("sheet-content").bounds();
        assert!(
            sheet.top() >= visible.top() && sheet.bottom() <= visible.bottom(),
            "sheet {sheet:?} outside {visible:?}"
        );
        let toast = window.find("notification").bounds();
        assert!(
            toast.top() >= visible.top() && toast.bottom() <= visible.bottom(),
            "notification {toast:?} outside {visible:?}"
        );
    })
    .unwrap();
}

#[guiraffe_gpui::test]
async fn notification_auto_dismisses_after_its_timer(cx: &mut TestAppContext) {
    cx.update(guiraffe_overlays::init);
    let (handle, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
        let view = cx.new(|cx| Workspace {
            saved: cx.new(|cx| InputState::new(window, cx)),
            draft: cx.new(|cx| InputState::new(window, cx)),
        });
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("notify", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("notification").is_some()
    })
    .await;
    // The default timeout is five seconds; the notification must remain
    // mounted before that deadline, not merely disappear eventually.
    for _ in 0..40 {
        cx.background_executor
            .advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("notification").is_some());
        })
        .unwrap();
    }
    cx.wait_for(handle.into(), Duration::from_secs(10), |window, _| {
        window.try_find("notification").is_none()
    })
    .await;
}

/// A view with one focusable control behind a dialog whose footer carries
/// both the confirm action and a `ModalClose` trigger.
struct Stealer {
    outside: Entity<InputState>,
}
impl Render for Stealer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_4()
            .child(Input::new(&self.outside).id("outside"))
            .child(
                Button::new("open")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Open…")
                    .on_click(|_, window, cx| {
                        OverlayHost::open(window, cx, Policy::default(), |dialog, _, _| {
                            dialog.title("Stolen focus").footer(
                                ModalFooter::new()
                                    .child(div().id("footer-close").child(
                                        ModalClose::new().trigger(|button| button.label("Cancel")),
                                    ))
                                    .child(ModalAction::new().child(Button::new("ok").label("OK"))),
                            )
                        })
                        .expect("modal");
                    }),
            )
            .child(
                Button::new("open-alert")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Alert…")
                    .on_click(|_, window, cx| {
                        OverlayHost::confirm(window, cx, "Stolen focus", "Continue?")
                            .expect("confirm");
                    }),
            )
    }
}

/// Opens the dialog, then moves focus back to the control behind it — what a
/// native web view or an always-on-top window does on its own.
async fn open_dialog_and_steal_focus(
    cx: &mut TestAppContext,
    open: &'static str,
) -> guiraffe_gpui::AnyWindowHandle {
    cx.update(guiraffe_overlays::init);
    let (handle, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
        let view = cx.new(|cx| Stealer {
            outside: cx.new(|cx| InputState::new(window, cx)),
        });
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(open, cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_some()
    })
    .await;
    cx.update_window(handle.into(), |root, window, cx| {
        let root = root.downcast::<Root>().unwrap().read(cx).view().clone();
        let outside = root.downcast::<Stealer>().unwrap().read(cx).outside.clone();
        let outside = outside.read(cx).focus_handle(cx);
        outside.focus(window, cx);
        window.render_frame(cx);
        assert!(
            outside.is_focused(window),
            "focus must sit outside the dialog"
        );
    })
    .unwrap();
    handle.into()
}

#[guiraffe_gpui::test]
async fn dialog_action_confirms_its_dialog_when_focus_was_stolen(cx: &mut TestAppContext) {
    let handle = open_dialog_and_steal_focus(cx, "open").await;
    cx.update_window(handle, |_, window, cx| {
        window.within(DIALOG).click("ok", cx);
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_none()
    })
    .await;
}

#[guiraffe_gpui::test]
async fn dialog_close_trigger_cancels_its_dialog_when_focus_was_stolen(cx: &mut TestAppContext) {
    let handle = open_dialog_and_steal_focus(cx, "open").await;
    cx.update_window(handle, |_, window, cx| {
        window
            .within(DIALOG)
            .within("footer-close")
            .click("close", cx);
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_none()
    })
    .await;
}

#[guiraffe_gpui::test]
async fn alert_dialog_default_buttons_reach_their_dialog_when_focus_was_stolen(
    cx: &mut TestAppContext,
) {
    let handle = open_dialog_and_steal_focus(cx, "open-alert").await;
    cx.update_window(handle, |_, window, cx| {
        window.within(DIALOG).click("ok", cx);
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG).is_none()
    })
    .await;
}
