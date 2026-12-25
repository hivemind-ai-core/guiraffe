//! Scoped themes (#268): two faceplates side by side, each with its own palette, over the
//! global theme. Every theme read inside a scope (GUIraffe's, Kit's, Base's) answers with
//! the scope's palette: in render, in paint, in deferred draws, in child views built again
//! on their own and in a live marker patched into the last frame. Nested scopes fall back to
//! the enclosing one, and changing one faceplate's palette rebuilds only that faceplate.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::kit::Sizable as _;
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::controls::{ToggleControl, ToggleStyle, ValueControl, ValueStyle};
use guiraffe_components::mapping::ValueMap;
use guiraffe_components::{SegmentedControl, Text};
use guiraffe_core::{ColorName, GuiraffeTheme, Rgb, Scheme, ThemePatch, theme_scope};
use guiraffe_gpui::{
    AnyView, AppContext, Background, Context, Entity, Hsla, IntoElement, ParentElement, Render,
    RenderOnce, Styled, TestAppContext, VisualTestContext, Window, canvas, deferred, div, px,
};

const BLACK_FACE: ThemePatch = ThemePatch::new()
    .scheme(Scheme::Dark)
    .background(Rgb::hex(0x141414))
    .track(Rgb::hex(0x3a3a3a))
    .text(Rgb::hex(0xf2f2f2))
    .primary(ColorName::Red)
    .accent(Rgb::hex(0xe03131));

const BROWN_FACE: ThemePatch = ThemePatch::new()
    .background(Rgb::hex(0x6b4a2b))
    .track(Rgb::hex(0x8a6a4a))
    .text(Rgb::hex(0xfaf0e0))
    .accent(Rgb::hex(0xfefefe));

/// What a probe read, in one phase.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    phase: &'static str,
    /// `GuiraffeTheme::primary_color`.
    primary: Rgb,
    /// The ladder's body and text.
    body: Rgb,
    text: Rgb,
    /// Kit's primary and Base's foreground token.
    kit_primary: Hsla,
    base_foreground: Hsla,
    /// The ladder's outline (left to the enclosing theme by every patch here).
    outline: Rgb,
    /// The global scope in effect.
    scope: Option<guiraffe_gpui::GlobalScopeId>,
}

type Log = Rc<RefCell<Vec<Seen>>>;

fn seen(phase: &'static str, cx: &guiraffe_gpui::App) -> Seen {
    let t = GuiraffeTheme::global(cx);
    Seen {
        phase,
        primary: t.primary_color(),
        body: t.surface_shades().body,
        text: t.surface_shades().text,
        kit_primary: guiraffe_components::kit::theme::Theme::global(cx).primary,
        base_foreground: guiraffe_components::kit::base::Theme::global(cx)
            .tokens
            .colors
            .foreground,
        outline: t.surface_shades().outline,
        scope: guiraffe_gpui::active_global_scope(),
    }
}

/// A view that records the theme it reads in render, in paint and in a deferred paint.
struct Probe {
    log: Log,
    renders: usize,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        self.log.borrow_mut().push(seen("render", cx));
        let (paint, late) = (self.log.clone(), self.log.clone());
        div()
            .size(px(8.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| paint.borrow_mut().push(seen("paint", cx)),
                )
                .size_full(),
            )
            .child(deferred(
                canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| late.borrow_mut().push(seen("deferred", cx)),
                )
                .size(px(1.)),
            ))
    }
}

/// The faceplate's own surface, read while its scope is in effect.
#[derive(IntoElement)]
struct Plate(Vec<AnyView>);

impl RenderOnce for Plate {
    fn render(self, _: &mut Window, cx: &mut guiraffe_gpui::App) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .bg(s.body.to_hsla())
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(self.0)
            .child(Text::new("Cutoff"))
    }
}

struct Face {
    patch: ThemePatch,
    controls: Vec<AnyView>,
    probe: Entity<Probe>,
    /// A probe in a scope nested in this one.
    inner: Option<(ThemePatch, Entity<Probe>)>,
    renders: usize,
}

impl Render for Face {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let mut children = self.controls.clone();
        children.push(self.probe.clone().into());
        let plate = div().w(px(170.)).child(Plate(children));
        let plate = match &self.inner {
            Some((patch, probe)) => plate.child(theme_scope(*patch, probe.clone())),
            None => plate,
        };
        theme_scope(self.patch, plate)
    }
}

struct Root {
    left: Entity<Face>,
    right: Entity<Face>,
    outside: Entity<Probe>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(10.))
            .child(self.left.clone())
            .child(self.right.clone())
            .child(self.outside.clone())
    }
}

struct Mounted {
    root: Entity<Root>,
    left_log: Log,
    right_log: Log,
    inner_log: Log,
    outside_log: Log,
}

fn probe(cx: &mut guiraffe_gpui::App) -> (Entity<Probe>, Log) {
    let log = Log::default();
    let probe = cx.new(|_| Probe {
        log: log.clone(),
        renders: 0,
    });
    (probe, log)
}

fn controls(
    window: &mut Window,
    cx: &mut guiraffe_gpui::App,
) -> (Vec<AnyView>, Entity<ValueControl>) {
    let knob = ValueControl::new()
        .mapping(ValueMap::new(0.0, 1.0))
        .value(0.6)
        .label("Drive")
        .style(ValueStyle {
            length: Some(40.),
            ..ValueStyle::KNOB
        })
        .build(window, cx);
    let views: Vec<AnyView> = vec![
        knob.clone().into(),
        ValueControl::new()
            .mapping(ValueMap::new(0.0, 1.0))
            .value(0.4)
            .style(ValueStyle {
                length: Some(120.),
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
    ];
    (views, knob)
}

fn mount(cx: &mut TestAppContext) -> (Mounted, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (root, vcx) = cx.add_window_view(|window, cx| {
        let (left_probe, left_log) = probe(cx);
        let (right_probe, right_log) = probe(cx);
        let (inner_probe, inner_log) = probe(cx);
        let (outside, outside_log) = probe(cx);
        let (left_controls, knob) = controls(window, cx);
        let (right_controls, _) = controls(window, cx);
        let left = cx.new(|_| Face {
            patch: BLACK_FACE,
            controls: left_controls,
            probe: left_probe,
            inner: Some((ThemePatch::new().accent(Rgb::hex(0x2f9e44)), inner_probe)),
            renders: 0,
        });
        let right = cx.new(|_| Face {
            patch: BROWN_FACE,
            controls: right_controls,
            probe: right_probe,
            inner: None,
            renders: 0,
        });
        built = Some((left_log, right_log, inner_log, outside_log, knob));
        Root {
            left,
            right,
            outside,
        }
    });
    vcx.run_until_parked();
    let (left_log, right_log, inner_log, outside_log, _knob) = built.unwrap();
    (
        Mounted {
            root,
            left_log,
            right_log,
            inner_log,
            outside_log,
        },
        vcx,
    )
}

fn last(log: &Log, phase: &str) -> Seen {
    *log.borrow()
        .iter()
        .rev()
        .find(|s| s.phase == phase)
        .unwrap_or_else(|| panic!("no {phase} read"))
}

fn assert_palette(log: &Log, patch: &ThemePatch, what: &str) {
    for phase in ["render", "paint", "deferred"] {
        let s = last(log, phase);
        assert_eq!(
            Some(s.primary),
            patch.primary_exact,
            "{what} {phase} primary"
        );
        assert_eq!(Some(s.body), patch.surfaces.body, "{what} {phase} body");
        assert_eq!(Some(s.text), patch.surfaces.text, "{what} {phase} text");
        assert_eq!(
            Some(s.kit_primary),
            patch.primary_exact.map(Rgb::to_hsla),
            "{what} {phase} Kit primary"
        );
        assert_eq!(
            Some(s.base_foreground),
            patch.surfaces.text.map(Rgb::to_hsla),
            "{what} {phase} Base foreground"
        );
    }
}

fn quads_with(vcx: &mut VisualTestContext, color: Rgb) -> Vec<guiraffe_gpui::Quad> {
    let background = Background::from(color.to_hsla());
    vcx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|q| q.background == background)
            .collect()
    })
}

/// The left edges (logical px) of the quads filled with `color`.
fn quad_xs(vcx: &mut VisualTestContext, color: Rgb) -> Vec<f32> {
    let scale = vcx.update(|window, _| window.scale_factor());
    quads_with(vcx, color)
        .iter()
        .map(|q| q.bounds.origin.x.0 / scale)
        .collect()
}

#[guiraffe_gpui::test]
fn two_faceplates_read_and_paint_their_own_palettes(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    assert_palette(&m.left_log, &BLACK_FACE, "left");
    assert_palette(&m.right_log, &BROWN_FACE, "right");

    // Outside both faceplates: the global theme.
    let global = vcx.update(|_, cx| seen("render", cx));
    let outside = last(&m.outside_log, "render");
    assert_eq!(outside, global);
    assert_ne!(outside.primary, Rgb::hex(0xe03131));

    // Nested: the inner scope sets only the accent; the rest is the left faceplate's.
    let inner = last(&m.inner_log, "paint");
    assert_eq!(inner.primary, Rgb::hex(0x2f9e44), "inner token");
    assert_eq!(
        inner.body,
        Rgb::hex(0x141414),
        "falls back to the enclosing scope"
    );
    assert_eq!(
        inner.text,
        Rgb::hex(0xf2f2f2),
        "falls back to the enclosing scope"
    );

    // Painted: each faceplate's surface, its switch fill (Kit's primary) and its control
    // ring (the segmented track) are on its own half, and nowhere else.
    for (patch, side) in [(BLACK_FACE, "left"), (BROWN_FACE, "right")] {
        for (token, color) in [
            ("background", patch.surfaces.body),
            ("accent", patch.primary_exact),
            ("track", patch.surfaces.track),
        ] {
            let xs = quad_xs(vcx, color.unwrap());
            assert!(!xs.is_empty(), "{side} {token} is painted");
            // The left faceplate spans x 0..170, the right one 180..350.
            let own = |x: f32| {
                if side == "left" {
                    x < 170.0
                } else {
                    (180.0..350.0).contains(&x)
                }
            };
            assert!(
                xs.iter().all(|x| own(*x)),
                "{side} {token} stays on its own faceplate: {xs:?}"
            );
        }
    }
}

#[guiraffe_gpui::test]
fn a_child_view_built_on_its_own_keeps_its_scope(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    let (left, probe) = vcx.update(|_, cx| {
        let left = m.root.read(cx).left.clone();
        let probe = left.read(cx).probe.clone();
        (left, probe)
    });
    let face_renders = vcx.update(|_, cx| left.read(cx).renders);
    let probe_renders = vcx.update(|_, cx| probe.read(cx).renders);
    m.left_log.borrow_mut().clear();
    vcx.update(|_, cx| cx.notify(probe.entity_id()));
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| probe.read(cx).renders),
        probe_renders + 1
    );
    assert_eq!(
        vcx.update(|_, cx| left.read(cx).renders),
        face_renders,
        "the faceplate is not built again"
    );
    assert_palette(&m.left_log, &BLACK_FACE, "probe built on its own");
}

#[guiraffe_gpui::test]
fn changing_one_palette_rebuilds_only_that_faceplate(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    let (left, right) = vcx.update(|_, cx| {
        let r = m.root.read(cx);
        (r.left.clone(), r.right.clone())
    });
    let left_probe = vcx.update(|_, cx| left.read(cx).probe.clone());
    let before = vcx.update(|_, cx| (left.read(cx).renders, left_probe.read(cx).renders));
    let green = BROWN_FACE.accent(Rgb::hex(0x37b24d));
    vcx.update(|_, cx| {
        right.update(cx, |face, cx| {
            face.patch = green;
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert_palette(&m.right_log, &green, "right after the change");
    assert_eq!(
        vcx.update(|_, cx| (left.read(cx).renders, left_probe.read(cx).renders)),
        before,
        "the other faceplate is not rebuilt"
    );
    assert!(
        !quads_with(vcx, Rgb::hex(0x37b24d)).is_empty(),
        "the new accent is painted"
    );
    assert!(
        quads_with(vcx, Rgb::hex(0xfefefe)).is_empty(),
        "the old accent is gone"
    );
    // Equal patches share one resolved scope: the left one is unchanged.
    assert_palette(&m.left_log, &BLACK_FACE, "left after the change");
}

/// Many scopes in one view: one probe per patch, or (`probes` false) bare scopes.
struct Many {
    patches: Vec<ThemePatch>,
    probes: Vec<Entity<Probe>>,
}

impl Render for Many {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_wrap()
            .children(
                self.patches
                    .iter()
                    .enumerate()
                    .map(|(i, patch)| match self.probes.get(i) {
                        Some(probe) => theme_scope(*patch, probe.clone()),
                        None => theme_scope(*patch, div().size(px(1.))),
                    }),
            )
    }
}

fn accent(i: usize) -> ThemePatch {
    BLACK_FACE.accent(Rgb::hex(0x100000 + i as u32))
}

#[guiraffe_gpui::test]
fn two_hundred_faceplates_in_one_frame_each_keep_their_palette(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut logs = Vec::new();
    let (many, vcx) = cx.add_window_view(|_, cx| {
        let patches: Vec<ThemePatch> = (0..200).map(accent).collect();
        let probes = patches
            .iter()
            .map(|_| {
                let (probe, log) = probe(cx);
                logs.push(log);
                probe
            })
            .collect();
        Many { patches, probes }
    });
    vcx.run_until_parked();
    let check = |logs: &[Log]| {
        for (i, log) in logs.iter().enumerate() {
            assert_palette(log, &accent(i), &format!("faceplate {i}"));
        }
    };
    check(&logs);
    assert!(vcx.update(|_, cx| guiraffe_core::theme_scope::resolved_scope_count(cx)) >= 200);
    // Frames later (after the registry's sweep), every faceplate still paints its own.
    for _ in 0..3 {
        vcx.update(|_, cx| cx.notify(many.entity_id()));
        vcx.run_until_parked();
    }
    check(&logs);
}

#[guiraffe_gpui::test]
fn an_idle_faceplate_keeps_its_scope_while_many_others_come_and_go(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    let (left, probe) = vcx.update(|_, cx| {
        let left = m.root.read(cx).left.clone();
        let probe = left.read(cx).probe.clone();
        (left, probe)
    });
    let face_renders = vcx.update(|_, cx| left.read(cx).renders);
    // Another window resolves 300 fresh patches a frame, for six frames.
    let (churn, churn_cx) = vcx.update(|_, cx| {
        let window = cx
            .open_window(Default::default(), |_, cx| {
                cx.new(|_| Many {
                    patches: Vec::new(),
                    probes: Vec::new(),
                })
            })
            .unwrap();
        (window, cx.windows().len())
    });
    let _ = churn_cx;
    for frame in 0..6 {
        vcx.update(|_, cx| {
            churn
                .update(cx, |many, _, cx| {
                    many.patches = (0..300).map(|i| accent(1000 + frame * 300 + i)).collect();
                    cx.notify();
                })
                .unwrap();
        });
        vcx.run_until_parked();
    }
    let count = vcx.update(|_, cx| guiraffe_core::theme_scope::resolved_scope_count(cx));
    // Each frame resolves 300 new scopes (bare, no views inside) and stops using the
    // previous 300. The sweep after a frame keeps only scopes a drawn view can be put back in
    // (the mounted faceplates' few), so the churn never accumulates.
    assert!(
        count <= 2 * 300 + 8,
        "scopes no longer used are freed: {count} kept"
    );
    // The idle faceplate's view, built again on its own, is still in its scope.
    m.left_log.borrow_mut().clear();
    vcx.update(|_, cx| cx.notify(probe.entity_id()));
    vcx.run_until_parked();
    assert_palette(
        &m.left_log,
        &BLACK_FACE,
        "idle faceplate's view built on its own",
    );
    assert_eq!(vcx.update(|_, cx| left.read(cx).renders), face_renders);
}

#[guiraffe_gpui::test]
fn equal_patches_share_one_resolved_scope(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut logs = Vec::new();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let probes = (0..3)
            .map(|_| {
                let (probe, log) = probe(cx);
                logs.push(log);
                probe
            })
            .collect();
        Many {
            patches: vec![BLACK_FACE, BLACK_FACE, BROWN_FACE],
            probes,
        }
    });
    vcx.run_until_parked();
    let scope = |i: usize| last(&logs[i], "render").scope;
    assert!(scope(0).is_some());
    assert_eq!(scope(0), scope(1), "equal patches share one scope");
    assert_ne!(scope(0), scope(2));
}

#[guiraffe_gpui::test]
fn a_global_theme_change_reaches_scoped_faceplates(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    let outline = Rgb::hex(0x7a2bd9);
    vcx.update(|_, cx| {
        let mut theme = GuiraffeTheme::global(cx).clone();
        theme.surfaces_light.outline = outline;
        guiraffe_core::apply(theme, cx);
    });
    vcx.run_until_parked();
    // The brown faceplate (light, outline unset) takes the new outline and keeps its own
    // tokens; its views read it in every phase.
    for phase in ["render", "paint", "deferred"] {
        let s = last(&m.right_log, phase);
        assert_eq!(s.outline, outline, "{phase} reads the new global token");
        assert_eq!(
            Some(s.body),
            BROWN_FACE.surfaces.body,
            "{phase} keeps the patch"
        );
    }
}

#[guiraffe_gpui::test]
fn a_popover_inside_a_scope_paints_with_the_scope_palette(cx: &mut TestAppContext) {
    use guiraffe_components::button::Button;
    use guiraffe_components::kit::popover::Popover;
    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            theme_scope(
                BLACK_FACE.raised(Rgb::hex(0x5a1e8c)),
                div().p(px(20.)).child(
                    Popover::new("pop")
                        .open(true)
                        .trigger(
                            Button::new("open")
                                .with_size(guiraffe_components::kit::Size::Medium)
                                .label("Open"),
                        )
                        .content(|_, _, _| div().size(px(30.))),
                ),
            )
        }
    }
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| Host);
    vcx.run_until_parked();
    assert!(
        !quads_with(vcx, Rgb::hex(0x5a1e8c)).is_empty(),
        "the popover (a deferred view) paints the scope's raised surface"
    );
}
