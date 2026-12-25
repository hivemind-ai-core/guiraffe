//! Goldens of workstation-panel controls, in light and dark: icon transport buttons with a
//! latched Record, M / S / R toggle chips, a vertical fader, and a meter and meter bank
//! that fill their containers.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test panel_controls_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::controls::{
    ControlSize, CycleControl, CycleOption, ToggleControl, ToggleStyle, ValueControl, ValueStyle,
    Variant,
};
use guiraffe_components::{Level, MeterBank, MeterLevels, MeterOptions, ScaleSide};
use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Panel {
    transport: Vec<AnyView>,
    chips: Vec<AnyView>,
    fader: AnyView,
    meter: AnyView,
    bank: AnyView,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use guiraffe_components::button::Button;
        use guiraffe_components::icon::IconName;
        use guiraffe_core::props::Sizable;
        let button = |id: &'static str, icon: IconName| {
            Button::new(id)
                .icon(icon)
                .tooltip(id)
                .accessibility_label(id)
        };
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .child(button("Play", IconName::Play).small())
                            .child(button("Pause", IconName::Pause).small())
                            .children(self.transport.clone())
                            .child(button("Undo", IconName::Undo).xsmall()),
                    )
                    .child(div().flex().gap(px(2.)).children(self.chips.clone())),
            )
            .child(self.fader.clone())
            // Fixed containers: the meters take their length from them.
            .child(div().h(px(150.)).child(self.meter.clone()))
            .child(div().h(px(110.)).child(self.bank.clone()))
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
    snap.render(size(px(360.), px(176.)), |window, cx| {
        let transport: Vec<AnyView> = vec![
            ToggleControl::new(ToggleStyle {
                on_variant: Variant::Filled,
                on_color: Some(guiraffe_core::ColorName::Red),
                size: Some(ControlSize::Small),
                ..ToggleStyle::LATCHED
            })
            .label("Rec")
            .checked(true)
            .build(window, cx)
            .into(),
            ToggleControl::new(ToggleStyle {
                on_variant: Variant::Filled,
                on_color: Some(guiraffe_core::ColorName::Red),
                size: Some(ControlSize::Small),
                ..ToggleStyle::LATCHED
            })
            .label("Arm")
            .checked(false)
            .build(window, cx)
            .into(),
        ];
        let mut chips: Vec<AnyView> = [
            ("M", true, Some(guiraffe_core::ColorName::Orange)),
            ("S", false, None),
            ("R", true, Some(guiraffe_core::ColorName::Red)),
        ]
        .into_iter()
        .map(|(label, on, variant)| {
            ToggleControl::new(ToggleStyle {
                on_variant: Variant::Filled,
                on_color: variant,
                ..ToggleStyle::CHIP
            })
            .label(label)
            .checked(on)
            .build(window, cx)
            .into()
        })
        .collect();
        chips.push(
            CycleControl::new()
                .options(
                    [("4", "1/4"), ("8", "1/8"), ("16", "1/16")]
                        .map(|(value, label)| CycleOption::new(value, label)),
                )
                .value("8")
                .small()
                .variant(Variant::Subtle)
                .tooltip("Click for next, right-click for previous")
                .build(window, cx)
                .into(),
        );
        let fader = ValueControl::new()
            .style(ValueStyle {
                length: Some(140.),
                ..ValueStyle::FADER
            })
            .mapping(guiraffe_components::mapping::ValueMap::new(0.0, 1.0).step(0.01))
            .value(0.7)
            .label("Volume")
            .build(window, cx)
            .into();
        let meter = MeterBank::new(
            1,
            MeterOptions::stereo().fill().with_scale(ScaleSide::End),
            cx,
        );
        if let Some(feed) = meter.read(cx).level_cell(0) {
            feed.store(MeterLevels::stereo(
                Level::new(-9.0, -15.0),
                Level::new(-4.0, -11.0),
            ));
        }
        let bank = MeterBank::new(
            4,
            MeterOptions {
                thickness: 6.,
                ticks: Vec::new(),
                ..MeterOptions::default().fill()
            },
            cx,
        );
        for (i, feed) in MeterBank::level_cells(&bank, cx).iter().enumerate() {
            feed.store(MeterLevels::mono(Level::new(
                -30.0 + i as f32 * 8.0,
                -36.0 + i as f32 * 8.0,
            )));
        }
        cx.new(|_| Panel {
            transport,
            chips,
            fader,
            meter: meter.into(),
            bank: bank.into(),
        })
    })
    .unwrap()
}

#[test]
fn panel_controls_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "panel-controls-light"),
        (Scheme::Dark, "panel-controls-dark"),
    ] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
