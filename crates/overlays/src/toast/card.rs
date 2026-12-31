//! One toast's card: icon, message, action, countdown and close button.
use super::{
    Toast, ToastAction,
    lifecycle::{ENTER_DURATION, EXIT_DURATION, Phase},
};
use crate::OverlayHost;
use guiraffe_components::button::{Button, Variant};
use guiraffe_components::icon::{Icon, IconName};
use guiraffe_components::progress::Progress;
use guiraffe_components::styled::toast_shadow;
use guiraffe_core::ActiveTheme as _;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::{
    GuiraffeTheme, Severity,
    protocol::{ActionBus, ControlId, Source},
};
use guiraffe_gpui::{
    Animation, AnimationExt as _, App, Context, Div, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use guiraffe_gpui::{StyledExt as _, TestSupportExt as _, v_flex};
use guiraffe_motion::kit::animation::cubic_bezier;

/// How far a card slides in from its edge, and out again.
const SLIDE: Pixels = px(96.);

/// Only the progress indicator changes on a job update. Keep the status or
/// alert containing the message mounted and out of the update path.
pub(crate) struct JobProgress {
    pub percent: f32,
    pub label: SharedString,
}

impl Render for JobProgress {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Progress::new("toast-job-progress")
            .accessibility_label(self.label.clone())
            .value(self.percent)
            .color(GuiraffeTheme::global(cx).primary_color().to_hsla())
    }
}

pub(crate) struct ToastCard {
    pub job: Option<Entity<JobProgress>>,
    pub toast: Toast,
    host: WeakEntity<OverlayHost>,
    phase: Phase,
}

impl ToastCard {
    pub(super) fn new(
        toast: Toast,
        job: Option<Entity<JobProgress>>,
        host: WeakEntity<OverlayHost>,
    ) -> Self {
        Self {
            toast,
            job,
            host,
            phase: Phase::Entering,
        }
    }

    /// Show the toast's current state; redraws only when the card would change.
    pub fn sync(
        &mut self,
        toast: &Toast,
        job: Option<Entity<JobProgress>>,
        cx: &mut Context<Self>,
    ) {
        self.job = job;
        self.toast = toast.clone();
        cx.notify();
    }

    pub(super) fn begin_exit(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Exiting;
        cx.notify();
    }

    pub(super) fn finish_enter(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Present;
        cx.notify();
    }

    /// Take the toast out of the queue, which starts the card's exit.
    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let (id, card) = (self.toast.id, cx.entity_id());
        // The host updates this card, so wait until its handler has returned.
        window.defer(cx, move |window, cx| {
            let _ = host.update(cx, |host, cx| host.toast_dismissed(id, card, window, cx));
        });
    }

    fn icon(&self, cx: &App) -> Option<Icon> {
        let theme = cx.theme();
        let (icon, color) = match self.toast.severity {
            Severity::Neutral => return None,
            Severity::Info => (IconName::Info, theme.info),
            Severity::Success => (IconName::CircleCheck, theme.success),
            Severity::Warning => (IconName::TriangleAlert, theme.warning),
            Severity::Error => (IconName::CircleX, theme.danger),
        };
        Some(Icon::new(icon).text_color(color))
    }

    fn action(&self, action: &ToastAction, cx: &mut Context<Self>) -> Div {
        let id = self.toast.id;
        let ToastAction {
            label,
            control,
            action,
        } = action.clone();
        // The flex row sizes the wrapper to the button.
        div().flex().child(
            own_press(div()).child(
                Button::new(("guiraffe-toast-action", id.0))
                    .with_size(guiraffe_core::props::Size::Medium)
                    .label(label)
                    .on_click(cx.listener(move |card, _, window, cx| {
                        if let Some(control) = ControlId::lookup(&control, cx) {
                            let _ = ActionBus::dispatch_in(
                                control,
                                &action,
                                Source::Pointer,
                                window,
                                cx,
                            );
                        }
                        // The toast did its job.
                        card.dismiss(window, cx);
                    })),
            ),
        )
    }
}

/// Only a card's buttons take the pointer, so a toast never blocks what is under it (#236).
/// Stopping the press, not occluding, keeps the card hovered and its countdown paused.
fn own_press(button: Div) -> Div {
    button.on_any_mouse_down(|_, _, cx| cx.stop_propagation())
}

impl Render for ToastCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.toast.id;
        let severity = self.toast.severity;
        let message: SharedString = self.toast.message.clone().into();
        let icon = self.icon(cx);
        let exiting = self.phase == Phase::Exiting;
        let action = self.toast.action.clone().map(|a| self.action(&a, cx));
        let color = GuiraffeTheme::global(cx).primary_color().to_hsla();
        let hover = self.host.clone();
        let content = div()
            .id(("guiraffe-toast", id.0))
            .test_support()
            .w_full()
            .role(severity.role())
            .aria_label(SharedString::from(format!(
                "{}: {message}",
                severity.label()
            )))
            .on_hover(move |hovered, window, cx| {
                let _ = hover.update(cx, |host, cx| host.pause_toast(id, *hovered, window, cx));
            })
            .child(message)
            .children(action)
            .children(self.job.clone())
            .children(self.toast.progress().map(|left| {
                Progress::new("toast-progress")
                    .value(left * 100.)
                    .color(color)
            }));
        let away = if self.toast.position.is_top() {
            -SLIDE
        } else {
            SLIDE
        };

        div()
            .id("notification")
            .test_support()
            .h_flex()
            .group("")
            .relative()
            .w_full()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .rounded(cx.theme().radius_lg)
            .shadow(toast_shadow(1.))
            .py_3p5()
            .px_4()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .when(icon.is_some(), |this| this.pl_6())
                    .child(content),
            )
            .children(icon.map(|icon| div().absolute().top(px(18.)).left_4().child(icon)))
            .child(
                own_press(div())
                    .absolute()
                    .top_1()
                    .right_1()
                    .invisible()
                    .group_hover("", |this| this.visible())
                    .child(
                        Button::new("close")
                            .icon(IconName::Close)
                            .accessibility_label("Close")
                            .variant(Variant::Subtle)
                            .xsmall()
                            .on_click(cx.listener(|card, _, window, cx| {
                                cx.stop_propagation();
                                card.dismiss(window, cx);
                            })),
                    ),
            )
            .with_animation(
                ElementId::NamedInteger("slide-down".into(), exiting as u64),
                Animation::new(if exiting {
                    EXIT_DURATION
                } else {
                    ENTER_DURATION
                })
                .with_easing(cubic_bezier(0.25, 0.1, 0.25, 1.)),
                move |this, delta| {
                    let shown = if exiting { 1. - delta } else { delta };
                    // GPUI paints the shadow under the card and doesn't composite groups, so
                    // a translucent card shows its own shadow as a dark slab. The cube of the
                    // fade keeps the ink out of sight until the card covers it.
                    this.top(away * (1. - shown))
                        .opacity(shown)
                        .shadow(toast_shadow(shown.powi(3)))
                },
            )
    }
}
