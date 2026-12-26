//! A button draws the same size whether it is set on the button or inherited.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::button::Button;
use guiraffe_core::{Size, StylePatch, provide};
use guiraffe_gpui::{
    Context, Div, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, prelude::*,
};
use guiraffe_icons::IconName;

struct Sizes;

fn boxed(name: String, child: impl IntoElement) -> Div {
    div().debug_selector(move || name).child(child)
}

impl Render for Sizes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_start()
            .children(Size::ALL.map(|size| {
                let label = |id: &'static str| Button::new((id, size as usize)).label("Save");
                let icon = |id: &'static str| Button::new((id, size as usize)).icon(IconName::Star);
                div()
                    .flex()
                    .items_start()
                    .child(boxed(
                        format!("label-explicit-{size:?}"),
                        label("a").size(size),
                    ))
                    .child(boxed(
                        format!("icon-explicit-{size:?}"),
                        icon("b").size(size),
                    ))
                    .child(provide(
                        StylePatch::new().control_size(size),
                        div()
                            .flex()
                            .items_start()
                            .child(boxed(format!("label-inherited-{size:?}"), label("c")))
                            .child(boxed(format!("icon-inherited-{size:?}"), icon("d"))),
                    ))
            }))
    }
}

/// The size of the box called `name`, laid out in the last frame.
fn drawn(cx: &mut VisualTestContext, name: String) -> (f32, f32) {
    // Selectors are static; the few a test makes may leak.
    let bounds = cx.debug_bounds(Box::leak(name.into_boxed_str())).unwrap();
    (bounds.size.width.into(), bounds.size.height.into())
}

#[guiraffe_gpui::test]
fn a_size_draws_the_same_set_or_inherited(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, cx) = cx.add_window_view(|_, _| Sizes);
    cx.run_until_parked();
    for size in Size::ALL {
        let height = size.control_height();
        let label = drawn(cx, format!("label-explicit-{size:?}"));
        assert_eq!(label.1, height, "{size:?} label");
        assert_eq!(
            drawn(cx, format!("label-inherited-{size:?}")),
            label,
            "{size:?}"
        );
        for how in ["explicit", "inherited"] {
            let icon = drawn(cx, format!("icon-{how}-{size:?}"));
            assert_eq!(icon, (height, height), "{size:?} icon, {how}");
        }
    }
}
