use super::ListItem;
use gpui::{IntoElement, ParentElement as _, RenderOnce, Styled};
use guiraffe_core::ActiveTheme;
use guiraffe_gpui::v_flex;

#[derive(IntoElement)]
pub(super) struct Loading;

#[derive(IntoElement)]
struct LoadingItem;

fn placeholder(bar: gpui::Div) -> impl IntoElement {
    use gpui::{Animation, AnimationExt, bounce, ease_in_out};
    bar.with_animation(
        "skeleton",
        Animation::new(std::time::Duration::from_secs(2))
            .repeat()
            .with_easing(bounce(ease_in_out)),
        |bar, delta| bar.opacity(1.0 - delta * 0.5),
    )
}

impl RenderOnce for LoadingItem {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        ListItem::new("skeleton").disabled(true).child(
            v_flex()
                .gap_1p5()
                .overflow_hidden()
                .child(placeholder(
                    gpui::div()
                        .h_5()
                        .w_48()
                        .max_w_full()
                        .bg(cx.theme().skeleton),
                ))
                .child(placeholder(
                    gpui::div()
                        .h_3()
                        .w_64()
                        .max_w_full()
                        .bg(cx.theme().skeleton.opacity(0.5)),
                )),
        )
    }
}

impl RenderOnce for Loading {
    fn render(self, _window: &mut gpui::Window, _cx: &mut gpui::App) -> impl IntoElement {
        v_flex()
            .py_2p5()
            .gap_3()
            .child(LoadingItem)
            .child(LoadingItem)
            .child(LoadingItem)
    }
}
