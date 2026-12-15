//! Goldens of the knob and number field, in light and dark: a log cutoff knob, a bipolar pan
//! knob off centre, a knob with a modulation range, and number fields in several units.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test knob_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_components::controls::{ValueControl, ValueStyle};
use guiraffe_components::mapping::{Curve, Unit, ValueMap};
use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Panel(Vec<AnyView>, Vec<AnyView>);

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().gap(px(24.)).children(self.0.clone()))
            .child(div().flex().gap(px(12.)).children(self.1.clone()))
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
    snap.render(size(px(360.), px(160.)), |window, cx| {
        let hz = ValueMap::new(20.0, 20_000.0)
            .curve(Curve::Log)
            .unit(Unit::Hertz)
            .default_to(1_000.0);
        let knobs: Vec<AnyView> = vec![
            ValueControl::new()
                .mapping(hz)
                .value(2_500.0)
                .label("Cutoff")
                .style(ValueStyle {
                    length: Some(48.),
                    ..ValueStyle::KNOB
                })
                .build(window, cx)
                .into(),
            ValueControl::new()
                .mapping(ValueMap::new(-1.0, 1.0).bipolar(true).decimals(2))
                .value(-0.4)
                .label("Pan")
                .style(ValueStyle {
                    length: Some(48.),
                    ..ValueStyle::KNOB
                })
                .build(window, cx)
                .into(),
            ValueControl::new()
                .mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent))
                .value(0.5)
                .modulation(Some((0.3, 0.8)))
                .label("Depth")
                .style(ValueStyle {
                    length: Some(48.),
                    ..ValueStyle::KNOB
                })
                .build(window, cx)
                .into(),
        ];
        let fields: Vec<AnyView> = vec![
            ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(hz)
                .value(440.0)
                .build(window, cx)
                .into(),
            ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(
                    ValueMap::new(0.001, 10.0)
                        .curve(Curve::Log)
                        .unit(Unit::Seconds),
                )
                .value(0.25)
                .build(window, cx)
                .into(),
            ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(ValueMap::new(-96.0, 12.0).unit(Unit::Decibels))
                .value(-6.0)
                .build(window, cx)
                .into(),
            ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(ValueMap::new(0.0, 127.0).step(1.0).unit(Unit::Note))
                .value(61.0)
                .build(window, cx)
                .into(),
        ];
        cx.new(|_| Panel(knobs, fields))
    })
    .unwrap()
}

#[test]
fn knobs_and_number_fields_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [(Scheme::Light, "knobs-light"), (Scheme::Dark, "knobs-dark")] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

fn render_compact(scheme: Scheme) -> image::RgbaImage {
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
    snap.render(size(px(360.), px(140.)), |window, cx| {
        let levels: Vec<AnyView> = [0.2, 0.5, 0.8, 1.0]
            .into_iter()
            .map(|v| {
                ValueControl::new()
                    .mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent))
                    .value(v)
                    .style(ValueStyle {
                        length: Some(28.),
                        compact: true,
                        ..ValueStyle::KNOB
                    })
                    .build(window, cx)
                    .into()
            })
            .collect();
        let sizes: Vec<AnyView> = [
            guiraffe_core::Size::Xs,
            guiraffe_core::Size::Sm,
            guiraffe_core::Size::Md,
        ]
        .into_iter()
        .map(|size| {
            ValueControl::new()
                .style(ValueStyle {
                    size,
                    ..ValueStyle::NUMBER_FIELD
                })
                .mapping(
                    ValueMap::new(0.001, 10.0)
                        .curve(Curve::Log)
                        .unit(Unit::Seconds),
                )
                .value(0.25)
                .build(window, cx)
                .into()
        })
        .collect();
        cx.new(|_| Panel(levels, sizes))
    })
    .unwrap()
}

#[test]
fn compact_knobs_and_number_field_sizes_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "knobs-compact-light"),
        (Scheme::Dark, "knobs-compact-dark"),
    ] {
        let image = render_compact(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

type ModSpec = (
    f32,
    bool,
    Vec<guiraffe_components::controls::ModArc>,
    Option<f64>,
    bool,
);

fn render_mod(scheme: Scheme) -> image::RgbaImage {
    use guiraffe_components::controls::ModArc;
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
    snap.render(size(px(360.), px(120.)), |window, cx| {
        let theme = GuiraffeTheme::global(cx).clone();
        let ink = |c| {
            theme
                .variant(Some(c), guiraffe_core::Variant::Filled)
                .background
                .to_hsla()
        };
        use guiraffe_core::ColorName::{Green, Orange, Teal, Violet};
        let pct = || ValueMap::new(0.0, 1.0).unit(Unit::Percent);
        let specs: Vec<ModSpec> = vec![
            (
                48.,
                false,
                vec![ModArc::new(0.3, 0.7, ink(Orange))],
                Some(0.62),
                false,
            ),
            (
                48.,
                false,
                vec![
                    ModArc::new(0.2, 0.5, ink(Orange)),
                    ModArc::new(0.4, 0.9, ink(Teal)),
                    ModArc::new(0.5, 0.5, ink(Violet)),
                ],
                Some(0.35),
                true,
            ),
            (
                28.,
                true,
                vec![
                    ModArc::new(0.1, 0.6, ink(Teal)),
                    ModArc::new(0.55, 0.75, ink(Orange)),
                ],
                None,
                false,
            ),
        ];
        let knobs: Vec<AnyView> = specs
            .into_iter()
            .map(|(d, compact, arcs, live, inked)| {
                let knob = ValueControl::new()
                    .mapping(pct())
                    .value(0.5)
                    .style(ValueStyle {
                        length: Some(d),
                        compact,
                        ..ValueStyle::KNOB
                    })
                    .modulation_arcs(arcs)
                    .value_ink(inked.then(|| ink(Green)))
                    .build(window, cx);
                knob.update(cx, |k, cx| k.set_live(live, cx));
                knob.into()
            })
            .collect();
        cx.new(|_| Panel(knobs, Vec::new()))
    })
    .unwrap()
}

#[test]
fn modulation_arcs_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "knobs-mod-light"),
        (Scheme::Dark, "knobs-mod-dark"),
    ] {
        let image = render_mod(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

/// `ValueAppearance` options: an interactive value arc at rest (hidden), 2 px modulation
/// rings with a 4 px live dot on ring 0, a caption above, a caption below with no readout;
/// then a slider and a fader with a thin rail and a solid thumb.
fn render_appearance(scheme: Scheme) -> image::RgbaImage {
    use guiraffe_components::controls::{
        LiveRing, ModArc, ValueAppearance, ValueArc, ValueCaption, ValueThumb,
    };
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
    snap.render(size(px(360.), px(240.)), |window, cx| {
        let theme = GuiraffeTheme::global(cx).clone();
        let ink = |c| {
            theme
                .variant(Some(c), guiraffe_core::Variant::Filled)
                .background
                .to_hsla()
        };
        use guiraffe_core::ColorName::{Orange, Teal};
        let pct = || ValueMap::new(0.0, 1.0).unit(Unit::Percent);
        let d = ValueAppearance::DEFAULT;
        let thin = ValueAppearance {
            mod_width: Some(2.0),
            live_radius: Some(2.0),
            live_ring: LiveRing::Modulation(0),
            ..d
        };
        let specs: Vec<(ValueAppearance, Vec<ModArc>, Option<f64>)> = vec![
            (
                ValueAppearance {
                    value_arc: ValueArc::Interactive,
                    ..d
                },
                Vec::new(),
                None,
            ),
            (
                thin,
                vec![
                    ModArc::new(0.3, 0.8, ink(Orange)),
                    ModArc::new(0.4, 0.6, ink(Teal)),
                ],
                Some(0.7),
            ),
            (
                ValueAppearance {
                    caption: ValueCaption::Above,
                    ..d
                },
                Vec::new(),
                None,
            ),
            (
                ValueAppearance {
                    caption: ValueCaption::Below,
                    readout: false,
                    ..d
                },
                Vec::new(),
                None,
            ),
        ];
        let knobs: Vec<AnyView> = specs
            .into_iter()
            .map(|(appearance, arcs, live)| {
                let knob = ValueControl::new()
                    .mapping(pct())
                    .value(0.5)
                    .label("Drive")
                    .style(ValueStyle {
                        length: Some(48.),
                        appearance,
                        ..ValueStyle::KNOB
                    })
                    .modulation_arcs(arcs)
                    .build(window, cx);
                knob.update(cx, |k, cx| k.set_live(live, cx));
                knob.into()
            })
            .collect();
        let rail = ValueAppearance {
            track: Some(2.0),
            thumb: ValueThumb::Solid,
            thumb_radius: Some(5.0),
            ..thin
        };
        let tracks: Vec<AnyView> = [
            ValueStyle {
                length: Some(160.),
                appearance: rail,
                ..ValueStyle::SLIDER
            },
            ValueStyle {
                length: Some(90.),
                appearance: rail,
                ..ValueStyle::FADER
            },
        ]
        .into_iter()
        .map(|style| {
            let c = ValueControl::new()
                .mapping(pct())
                .value(0.4)
                .style(style)
                .modulation_arcs(vec![ModArc::new(0.4, 0.75, ink(Orange))])
                .build(window, cx);
            c.update(cx, |k, cx| k.set_live(Some(0.6), cx));
            c.into()
        })
        .collect();
        cx.new(|_| Panel(knobs, tracks))
    })
    .unwrap()
}

#[test]
fn appearance_options_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "knobs-appearance-light"),
        (Scheme::Dark, "knobs-appearance-dark"),
    ] {
        let image = render_appearance(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
