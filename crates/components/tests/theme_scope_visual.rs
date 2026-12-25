//! Golden of two scoped faceplates (#268) over the light global theme: near-black with red
//! dials, and warm brown with white dials. Each carries a knob, a slider, a switch, a select,
//! a segmented control and a label. A strip outside both keeps the global theme.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test theme_scope_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::controls::{ToggleControl, ToggleStyle, ValueControl, ValueStyle};
use guiraffe_components::mapping::ValueMap;
use guiraffe_components::{SegmentedControl, Text};
use guiraffe_core::{ColorName, GuiraffeTheme, Rgb, Scheme, ThemePatch, ThemeScopeExt, apply};
use guiraffe_gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, RenderOnce, Styled, Window,
    div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

const BLACK_FACE: ThemePatch = ThemePatch::new()
    .scheme(Scheme::Dark)
    .background(Rgb::hex(0x141414))
    .surface(Rgb::hex(0x1e1e1e))
    .raised(Rgb::hex(0x2a2a2a))
    .outline(Rgb::hex(0x4a4a4a))
    .track(Rgb::hex(0x3a3a3a))
    .text(Rgb::hex(0xf2f2f2))
    .dimmed(Rgb::hex(0xb0b0b0))
    .primary(ColorName::Red)
    .accent(Rgb::hex(0xe03131));

const BROWN_FACE: ThemePatch = ThemePatch::new()
    .scheme(Scheme::Dark)
    .background(Rgb::hex(0x5c3d22))
    .surface(Rgb::hex(0x6b4a2b))
    .raised(Rgb::hex(0x7a5634))
    .outline(Rgb::hex(0x94704c))
    .track(Rgb::hex(0x8a6a4a))
    .text(Rgb::hex(0xfaf0e0))
    .dimmed(Rgb::hex(0xe0d0b8))
    .primary(ColorName::Orange)
    .accent(Rgb::hex(0xfefefe));

/// The faceplate's own surface and label, read inside its scope.
#[derive(IntoElement)]
struct Plate(&'static str, Vec<AnyView>);

impl RenderOnce for Plate {
    fn render(self, _: &mut Window, cx: &mut guiraffe_gpui::App) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .w(px(170.))
            .h_full()
            .bg(s.body.to_hsla())
            .rounded(px(6.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(Text::new(self.0))
            .children(self.1)
    }
}

struct Panel {
    left: Vec<AnyView>,
    right: Vec<AnyView>,
    outside: Vec<AnyView>,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(10.))
            .flex()
            .gap(px(10.))
            .child(Plate("Overdrive", self.left.clone()).theme_scope(BLACK_FACE))
            .child(Plate("Chorus", self.right.clone()).theme_scope(BROWN_FACE))
            .child(Plate("Global", self.outside.clone()))
    }
}

fn controls(window: &mut Window, cx: &mut guiraffe_gpui::App) -> Vec<AnyView> {
    vec![
        ValueControl::new()
            .mapping(ValueMap::new(0.0, 1.0))
            .value(0.65)
            .label("Drive")
            .style(ValueStyle {
                length: Some(44.),
                ..ValueStyle::KNOB
            })
            .build(window, cx)
            .into(),
        ValueControl::new()
            .mapping(ValueMap::new(0.0, 1.0))
            .value(0.4)
            .style(ValueStyle {
                length: Some(140.),
                ..ValueStyle::SLIDER
            })
            .build(window, cx)
            .into(),
        ToggleControl::new(ToggleStyle::SWITCH)
            .label("Sync")
            .checked(true)
            .build(window, cx)
            .into(),
        guiraffe_components::SelectState::builder()
            .options(["Sine", "Saw"])
            .build(window, cx)
            .into(),
        SegmentedControl::new(["1", "2", "4"], cx).into(),
    ]
}

#[test]
fn two_scoped_faceplates() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    let mut snap = Snapshotter::new().unwrap().with_setup(|cx| {
        guiraffe_components::init(cx);
        apply(GuiraffeTheme::default(), cx);
    });
    let image = snap
        .render(size(px(560.), px(300.)), |window, cx| {
            let left = controls(window, cx);
            let right = controls(window, cx);
            let outside = controls(window, cx);
            cx.new(|_| Panel {
                left,
                right,
                outside,
            })
        })
        .unwrap();
    assert_snapshot("theme-scope-faceplates", &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
}
