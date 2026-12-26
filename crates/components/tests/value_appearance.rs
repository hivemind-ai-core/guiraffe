//! `ValueAppearance`: an interactive value arc re-renders on hover (the default never
//! does), a hidden readout and a caption keep the accessible name and value, a live dot on
//! a modulation ring still paints alone, and rail and thumb styling keep the hit geometry.
#![allow(clippy::unwrap_used, reason = "test assertions")]
use std::{cell::Cell, rc::Rc};

use guiraffe_gpui::test::{TestQueryExt as _, TestWindowExt as _};

use guiraffe_components::controls::{
    GesturePreset, LiveRing, ModArc, ValueAppearance, ValueArc, ValueCaption, ValueControl,
    ValueStyle, ValueThumb,
};
use guiraffe_components::mapping::ValueMap;
use guiraffe_core::live::LivePublisher;
use guiraffe_core::protocol::{ActionBus, ControlId};
use guiraffe_gpui::{
    AnyView, App, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

struct Host(AnyView);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(216.)).p(px(20.)).child(self.0.clone())
    }
}

fn mount<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    style: ValueStyle,
    arcs: Vec<ModArc>,
) -> (Entity<ValueControl>, &'a mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let path = path.to_owned();
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let c = ValueControl::new()
            .mapping(ValueMap::new(0.0, 1.0).decimals(2))
            .value(0.5)
            .label("Depth")
            .style(style)
            .modulation_arcs(arcs)
            .path(path)
            .build(window, cx);
        built = Some(c.clone());
        Host(c.into())
    });
    // The test pointer starts at (0, 0): park it away from the control.
    vcx.simulate_mouse_move(point(px(500.), px(500.)), None, Modifiers::default());
    vcx.run_until_parked();
    (built.unwrap(), vcx)
}

fn notifications(vcx: &mut VisualTestContext, c: &Entity<ValueControl>) -> Rc<Cell<usize>> {
    let n = Rc::new(Cell::new(0));
    vcx.update(|_, cx| {
        let n = n.clone();
        cx.observe(c, move |_, _| n.set(n.get() + 1)).detach();
    });
    n
}

fn knob(appearance: ValueAppearance) -> ValueStyle {
    ValueStyle {
        length: Some(48.),
        appearance,
        ..ValueStyle::KNOB
    }
}

fn centre(
    vcx: &mut VisualTestContext,
    c: &Entity<ValueControl>,
) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
    vcx.update(|_, cx| c.read(cx).painted_bounds())
        .unwrap()
        .center()
}

#[guiraffe_gpui::test]
fn only_an_interactive_arc_rerenders_on_hover(cx: &mut TestAppContext) {
    for (policy, expected) in [(ValueArc::Always, 0), (ValueArc::Interactive, 2)] {
        let style = knob(ValueAppearance {
            value_arc: policy,
            ..ValueAppearance::DEFAULT
        });
        let (c, vcx) = mount(cx, &format!("a/knob-{expected}"), style, Vec::new());
        let always = policy == ValueArc::Always;
        let shown = |vcx: &mut VisualTestContext| vcx.update(|_, cx| c.read(cx).value_arc_shown());
        let n = notifications(vcx, &c);
        assert_eq!(shown(vcx), always, "{policy:?} at rest");
        let at = centre(vcx, &c);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| c.read(cx).hovered()));
        assert!(shown(vcx), "{policy:?} hovered");
        vcx.simulate_mouse_move(point(px(500.), px(500.)), None, Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(shown(vcx), always, "{policy:?} after leaving");
        assert_eq!(n.get(), expected, "{policy:?}");
    }
}

#[guiraffe_gpui::test]
fn an_interactive_arc_stays_through_a_drag_released_outside(cx: &mut TestAppContext) {
    let style = knob(ValueAppearance {
        value_arc: ValueArc::Interactive,
        ..ValueAppearance::DEFAULT
    });
    let (c, vcx) = mount(cx, "a/drag", style, Vec::new());
    let shown = |vcx: &mut VisualTestContext| vcx.update(|_, cx| c.read(cx).value_arc_shown());
    let none = Modifiers::default();
    let at = centre(vcx, &c);
    vcx.simulate_mouse_move(at, None, none);
    vcx.simulate_mouse_down(at, MouseButton::Left, none);
    vcx.run_until_parked();
    let outside = point(px(500.), px(500.));
    vcx.simulate_mouse_move(outside, MouseButton::Left, none);
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| c.read(cx).dragging()));
    assert!(
        !vcx.update(|_, cx| c.read(cx).hovered()),
        "the pointer left"
    );
    assert!(shown(vcx), "shown while dragging outside");
    vcx.simulate_mouse_up(outside, MouseButton::Left, none);
    vcx.run_until_parked();
    assert!(!vcx.update(|_, cx| c.read(cx).dragging()));
    assert!(!shown(vcx), "hidden after the release outside");
}

#[guiraffe_gpui::test]
fn no_readout_hides_a_compact_drag_readout(cx: &mut TestAppContext) {
    for readout in [true, false] {
        let style = ValueStyle {
            compact: true,
            ..knob(ValueAppearance {
                readout,
                ..ValueAppearance::DEFAULT
            })
        };
        let (c, vcx) = mount(cx, &format!("a/compact-{readout}"), style, Vec::new());
        let none = Modifiers::default();
        let at = centre(vcx, &c);
        vcx.simulate_mouse_down(at, MouseButton::Left, none);
        vcx.run_until_parked();
        vcx.simulate_mouse_move(point(at.x, at.y - px(20.)), MouseButton::Left, none);
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| c.read(cx).dragging()));
        let floating = vcx.update(|window, cx| {
            window.render_frame(cx);
            window
                .try_find(guiraffe_gpui::SharedString::from("knob-drag-readout"))
                .is_some()
        });
        assert_eq!(floating, readout, "readout: {readout}");
        vcx.simulate_mouse_up(point(at.x, at.y - px(20.)), MouseButton::Left, none);
        vcx.run_until_parked();
    }
}

#[guiraffe_gpui::test]
fn a_hidden_readout_keeps_the_accessible_name_and_value(cx: &mut TestAppContext) {
    let style = knob(ValueAppearance {
        caption: ValueCaption::Below,
        readout: false,
        ..ValueAppearance::DEFAULT
    });
    let (c, vcx) = mount(cx, "a/hidden", style, Vec::new());
    vcx.update(|window, cx| {
        let id = ControlId::lookup("a/hidden", cx).unwrap();
        let snapshot = ActionBus::query_in(id, window, cx).unwrap();
        let expected = format!("Depth: {}", c.read(cx).formatted());
        assert_eq!(snapshot.label.as_deref(), Some(expected.as_str()));
    });
    // Unified controls are observed for accessibility queries.
    vcx.update(|_, cx| c.update(cx, |k, cx| k.set_gesture_preset(GesturePreset::Unified, cx)));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        let node = window.find_by_label(&format!("Depth: {}", c.read(cx).formatted()));
        assert_eq!(node.value(), Some(c.read(cx).formatted().as_str()));
    });
}

#[guiraffe_gpui::test]
fn a_live_dot_on_a_ring_paints_without_a_knob_render(cx: &mut TestAppContext) {
    let style = knob(ValueAppearance {
        mod_width: Some(2.0),
        live_radius: Some(2.0),
        live_ring: LiveRing::Modulation(0),
        ..ValueAppearance::DEFAULT
    });
    let arcs = vec![ModArc::new(0.2, 0.8, guiraffe_gpui::red())];
    let (c, vcx) = mount(cx, "a/live", style, arcs);
    let live = vcx.update(|_, cx| c.update(cx, |k, cx| k.live_cell(cx)));
    vcx.run_until_parked();
    let n = notifications(vcx, &c);
    for v in [0.1, 0.6] {
        let writer = live.clone();
        std::thread::spawn(move || writer.set(Some(v)))
            .join()
            .unwrap();
        let notified = vcx.update(|_, cx: &mut App| LivePublisher::publish(cx));
        assert_eq!(notified, 1, "only the marker is notified");
        vcx.run_until_parked();
        assert!(
            vcx.update(|_, cx| c.read(cx).live_travel())
                .is_some_and(|t| (t - v).abs() < 1e-9)
        );
    }
    assert_eq!(n.get(), 0, "the knob itself is never notified");
    // A style change reaches the marker; the cell keeps working after it.
    vcx.update(|_, cx| {
        c.update(cx, |k, cx| {
            let mut s = *k.style();
            s.appearance.live_ring = LiveRing::Value;
            k.set_style(s, cx);
        })
    });
    vcx.run_until_parked();
    live.set(Some(0.3));
    assert_eq!(vcx.update(|_, cx: &mut App| LivePublisher::publish(cx)), 1);
}

#[guiraffe_gpui::test]
fn rail_and_thumb_styling_keep_the_hit_geometry(cx: &mut TestAppContext) {
    let mut values = Vec::new();
    for appearance in [
        ValueAppearance::DEFAULT,
        ValueAppearance {
            track: Some(2.0),
            thumb: ValueThumb::Solid,
            thumb_radius: Some(4.0),
            mod_width: Some(1.0),
            ..ValueAppearance::DEFAULT
        },
    ] {
        let style = ValueStyle {
            appearance,
            ..ValueStyle::SLIDER
        };
        let path = format!("a/slider-{}", values.len());
        let (c, vcx) = mount(cx, &path, style, Vec::new());
        let b = vcx.update(|_, cx| c.read(cx).painted_bounds()).unwrap();
        // An absolute press a third of the way along.
        let at = point(b.left() + b.size.width / 3.0, b.center().y);
        vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        vcx.run_until_parked();
        values.push(vcx.update(|_, cx| c.read(cx).value()));
    }
    assert_ne!(values[0], 0.5, "the press moved the value");
    assert_eq!(values[0], values[1]);
}
