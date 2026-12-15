//! Goldens of the XY pad, in light and dark: a free pad with a modulation region and a live
//! marker with its trail, a gridded pad, and a disabled one.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test xypad_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_components::controls::{XyGrid, XyPadControl, XyRange};
use guiraffe_components::mapping::{Unit, ValueMap};
use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Panel(Vec<AnyView>);

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(16.))
            .flex()
            .gap(px(16.))
            .children(self.0.clone())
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
    snap.render(size(px(400.), px(140.)), |window, cx| {
        let pct = || ValueMap::new(0.0, 1.0).unit(Unit::Percent);
        let free = XyPadControl::new()
            .x_mapping(pct())
            .y_mapping(pct())
            .value(0.3, 0.6)
            .modulation(Some(XyRange::new((0.2, 0.6), (0.4, 0.9))))
            .trail(8)
            .size(108., 108.)
            .build(window, cx);
        free.update(cx, |p, cx| {
            for i in 0..6 {
                let t = f64::from(i) / 10.0;
                p.set_live(Some((0.35 + t * 0.5, 0.5 + t * 0.6)), cx);
            }
        });
        let gridded = XyPadControl::new()
            .x_mapping(pct())
            .y_mapping(pct())
            .value(0.75, 0.25)
            .grid(Some(XyGrid::new(4, 4)))
            .size(108., 108.)
            .build(window, cx);
        let disabled = XyPadControl::new()
            .value(0.5, 0.5)
            .disabled(true)
            .size(108., 108.)
            .build(window, cx);
        let pads: Vec<AnyView> = vec![free.into(), gridded.into(), disabled.into()];
        cx.new(|_| Panel(pads))
    })
    .unwrap()
}

#[test]
fn xy_pads_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [(Scheme::Light, "xypad-light"), (Scheme::Dark, "xypad-dark")] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
