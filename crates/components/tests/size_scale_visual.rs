//! Goldens of the five steps of `Size`, `Xs` at the top to `Xl` at the bottom, on the controls
//! that take their dimensions from the step: Avatar, Badge, Checkbox, Switch and Progress.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test size_scale_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::icon::{Icon, IconName};
use guiraffe_components::{
    Avatar, AvatarProps, Badge, BadgeProps, Checkbox, CheckboxProps, Progress, ProgressProps,
    Switch, SwitchProps,
};
use guiraffe_core::{GuiraffeTheme, Scheme, Size, apply};
use guiraffe_gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Scale;

impl Render for Scale {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        let steps = [Size::Xs, Size::Sm, Size::Md, Size::Lg, Size::Xl];
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(steps.into_iter().enumerate().map(|(ix, step)| {
                let avatar = || {
                    Avatar::new().props(AvatarProps {
                        name: Some("Ada Lovelace".into()),
                        size: step,
                    })
                };
                let badge = |count| {
                    Badge::new().props(BadgeProps {
                        count,
                        size: step,
                        ..Default::default()
                    })
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(24.))
                    .child(badge(7).child(avatar()))
                    .child(badge(120).child(avatar()))
                    .child(badge(0).icon(Icon::new(IconName::Check)).child(avatar()))
                    .child(
                        Checkbox::new(("checkbox", ix))
                            .props(CheckboxProps {
                                size: step,
                                checked: true,
                                ..Default::default()
                            })
                            .label("Check"),
                    )
                    .child(
                        Switch::new(("switch", ix))
                            .props(SwitchProps {
                                size: step,
                                checked: true,
                                ..Default::default()
                            })
                            .label("Switch"),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .child(Progress::new(("progress", ix)).props(ProgressProps {
                                value: 60.,
                                size: step,
                                ..Default::default()
                            })),
                    )
            }))
    }
}

fn render(scheme: Scheme) -> image::RgbaImage {
    let mut snap = Snapshotter::new().unwrap().with_setup(move |cx| {
        guiraffe_components::init(cx);
        apply(
            GuiraffeTheme {
                scheme,
                ..Default::default()
            },
            cx,
        );
    });
    snap.render(size(px(860.), px(400.)), |_, cx| cx.new(|_| Scale))
        .unwrap()
}

#[test]
fn size_scale_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "size-scale-light"),
        (Scheme::Dark, "size-scale-dark"),
    ] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
