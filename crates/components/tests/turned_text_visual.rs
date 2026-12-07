//! Goldens of turned text, in light and dark: a quarter turn each way, whole and truncated
//! with an ellipsis, each on a sunken strip as tall as its box, plus a dimmed small title
//! as on a device card.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test turned_text_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use gpui_kit::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_components::{QuarterTurn, Text};
use guiraffe_core::{GuiraffeTheme, Scheme, Size, SurfaceKind, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Panel;

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        let strip = |text: Text| {
            div()
                .bg(s.of(SurfaceKind::Sunken).to_hsla())
                .p(px(4.))
                .flex()
                .flex_col()
                .child(text)
        };
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(16.))
            .flex()
            .items_start()
            .gap(px(16.))
            .child(strip(Text::new("Reverb").rotate(QuarterTurn::Ccw)))
            .child(strip(Text::new("Delay Line").rotate(QuarterTurn::Cw)))
            .child(strip(
                Text::new("Multiband Compressor")
                    .rotate(QuarterTurn::Ccw)
                    .truncate(true)
                    .h(px(90.)),
            ))
            .child(strip(
                Text::new("Multiband Compressor")
                    .rotate(QuarterTurn::Cw)
                    .truncate(true)
                    .h(px(90.)),
            ))
            .child(strip(
                Text::new("Granular Synth")
                    .size(Size::Sm)
                    .dimmed(true)
                    .rotate(QuarterTurn::Ccw)
                    .truncate(true)
                    .h(px(120.)),
            ))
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
    snap.render(size(px(260.), px(190.)), |_, cx| cx.new(|_| Panel))
        .unwrap()
}

#[test]
fn turned_text_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "turned-text-light"),
        (Scheme::Dark, "turned-text-dark"),
    ] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
