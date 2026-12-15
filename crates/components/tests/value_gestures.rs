//! Shared value gestures (#223) in every ValueControl look: Alt/Option-drag is fine like
//! Shift and starts from the current value, modifier changes mid-drag never jump, and
//! Control-click restores the reset value once, on knobs, sliders, faders and fields.
use std::{cell::RefCell, rc::Rc};

use guiraffe_gpui::test::TestWindowExt as _;
use guiraffe_gpui::{
    AnyView, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Point,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};
use guiraffe_components::controls::*;
use guiraffe_components::mapping::ValueMap;

struct Host(Vec<AnyView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(240.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(self.0.clone())
    }
}

const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers {
    control: true,
    ..NONE
};

// --- Knob ------------------------------------------------------------------------

/// A knob over 0..=100, default 30, starting at 50. Its dial centre is at (20, 20).
fn knob(cx: &mut TestAppContext, disabled: bool) -> (Entity<ValueControl>, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let k = ValueControl::new()
            .mapping(ValueMap::new(0.0, 100.0).default_to(30.0))
            .value(50.0)
            .disabled(disabled)
            .build(window, cx);
        built = Some(k.clone());
        Host(vec![k.into()])
    });
    let k = built.expect("built");
    vcx.run_until_parked();
    (k, vcx)
}

fn knob_events(
    vcx: &mut VisualTestContext,
    k: &Entity<ValueControl>,
) -> Rc<RefCell<Vec<ValueEvent>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(k, move |_, e: &ValueEvent, _| {
            // Hover is covered in value_hover.rs.
            if !matches!(e, ValueEvent::Hover(_)) {
                seen.borrow_mut().push(*e)
            }
        })
        .detach();
    });
    seen
}

/// Drag the knob up by `dy` px with `mods` held and return the change.
fn knob_drag(
    vcx: &mut VisualTestContext,
    k: &Entity<ValueControl>,
    dy: f32,
    mods: Modifiers,
) -> f64 {
    let before = vcx.update(|_, cx| k.read(cx).value());
    let at = point(px(20.), px(20.));
    vcx.simulate_mouse_down(at, MouseButton::Left, mods);
    vcx.simulate_mouse_move(at - point(px(0.), px(dy)), MouseButton::Left, mods);
    vcx.simulate_mouse_up(at - point(px(0.), px(dy)), MouseButton::Left, mods);
    vcx.run_until_parked();
    vcx.update(|_, cx| k.read(cx).value()) - before
}

#[guiraffe_gpui::test]
fn knob_alt_drag_is_fine_like_shift(cx: &mut TestAppContext) {
    let (k, vcx) = knob(cx, false);
    let plain = knob_drag(vcx, &k, 40., NONE);
    assert!((plain - 20.0).abs() < 1e-6, "{plain}");
    let alt = knob_drag(vcx, &k, 40., ALT);
    let shift = knob_drag(vcx, &k, 40., SHIFT);
    assert!((alt - 2.0).abs() < 1e-6, "{alt}");
    assert!((shift - alt).abs() < 1e-9, "{shift} vs {alt}");
}

#[guiraffe_gpui::test]
fn knob_modifier_changes_mid_drag_do_not_jump(cx: &mut TestAppContext) {
    let (k, vcx) = knob(cx, false);
    let at = point(px(20.), px(20.));
    let preview = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|_, cx| k.read(cx).formatted())
    };
    vcx.simulate_mouse_down(at, MouseButton::Left, NONE);
    vcx.simulate_mouse_move(at - point(px(0.), px(20.)), MouseButton::Left, NONE);
    let plain = preview(vcx);
    assert_eq!(plain, "60");
    // Alt down at the same spot: no jump; 20 px more moves a tenth as far.
    vcx.simulate_mouse_move(at - point(px(0.), px(20.)), MouseButton::Left, ALT);
    assert_eq!(preview(vcx), plain);
    vcx.simulate_mouse_move(at - point(px(0.), px(40.)), MouseButton::Left, ALT);
    assert_eq!(preview(vcx), "61");
    // Alt up: again no jump, then full speed.
    vcx.simulate_mouse_move(at - point(px(0.), px(40.)), MouseButton::Left, NONE);
    assert_eq!(preview(vcx), "61");
    vcx.simulate_mouse_move(at - point(px(0.), px(60.)), MouseButton::Left, NONE);
    vcx.simulate_mouse_up(at - point(px(0.), px(60.)), MouseButton::Left, NONE);
    vcx.run_until_parked();
    assert!((vcx.update(|_, cx| k.read(cx).value()) - 71.0).abs() < 1e-6);
}

#[guiraffe_gpui::test]
fn knob_control_click_resets_once_without_dragging(cx: &mut TestAppContext) {
    let (k, vcx) = knob(cx, false);
    let seen = knob_events(vcx, &k);
    let at = point(px(20.), px(20.));
    vcx.simulate_mouse_down(at, MouseButton::Left, CTRL);
    vcx.run_until_parked();
    assert!(!vcx.update(|_, cx| k.read(cx).dragging()), "no drag starts");
    vcx.simulate_mouse_move(at - point(px(0.), px(30.)), MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(at - point(px(0.), px(30.)), MouseButton::Left, CTRL);
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| k.read(cx).value()), 30.0);
    assert!(
        matches!(seen.borrow().as_slice(), [ValueEvent::Changed(v, _)] if *v == 30.0),
        "{:?}",
        seen.borrow()
    );
}

#[guiraffe_gpui::test]
fn a_disabled_knob_ignores_the_gestures(cx: &mut TestAppContext) {
    let (k, vcx) = knob(cx, true);
    let seen = knob_events(vcx, &k);
    vcx.simulate_mouse_down(point(px(20.), px(20.)), MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(point(px(20.), px(20.)), MouseButton::Left, CTRL);
    assert_eq!(knob_drag(vcx, &k, 40., ALT), 0.0);
    assert!(seen.borrow().is_empty());
}

// --- Sliders -----------------------------------------------------------------------

/// A 0..=100 slider (step 1) at 50 whose reset value (30) is neither its value nor its
/// min: the SLIDER preset (absolute) horizontally, the FADER preset (relative) vertically.
fn slider(
    cx: &mut TestAppContext,
    vertical: bool,
    disabled: bool,
) -> (Entity<ValueControl>, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let preset = if vertical {
            ValueStyle::FADER
        } else {
            ValueStyle::SLIDER
        };
        let s = ValueControl::new()
            .style(ValueStyle {
                length: Some(216.),
                ..preset
            })
            .mapping(ValueMap::new(0.0, 100.0).step(1.0))
            .value(50.0)
            .reset_value(30.0)
            .disabled(disabled)
            .build(window, cx);
        built = Some(s.clone());
        Host(vec![s.into()])
    });
    let s = built.expect("built");
    vcx.run_until_parked();
    (s, vcx)
}

fn slider_events(
    vcx: &mut VisualTestContext,
    s: &Entity<ValueControl>,
) -> Rc<RefCell<Vec<ValueEvent>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(s, move |_, e: &ValueEvent, _| {
            // Hover is covered in value_hover.rs.
            if !matches!(e, ValueEvent::Hover(_)) {
                seen.borrow_mut().push(*e)
            }
        })
        .detach();
    });
    seen
}

/// The point on the track at `value`, and the thumb's travel span in px.
fn on_track(
    vcx: &mut VisualTestContext,
    s: &Entity<ValueControl>,
    vertical: bool,
    value: f32,
) -> (Point<Pixels>, f32) {
    let b = vcx.update(|window, cx| {
        window.render_frame(cx);
        s.read(cx).painted_bounds().expect("painted")
    });
    let len = f32::from(if vertical {
        b.size.height
    } else {
        b.size.width
    });
    let g = TrackGeometry::new(len, vertical);
    let at = g.offset_of(f64::from(value) / 100.0);
    let p = if vertical {
        point(b.center().x, b.bottom() - px(at))
    } else {
        point(b.left() + px(at), b.center().y)
    };
    (p, g.usable())
}

/// `d` px towards larger values.
fn toward(vertical: bool, d: f32) -> Point<Pixels> {
    if vertical {
        point(px(0.), px(-d))
    } else {
        point(px(d), px(0.))
    }
}

/// The value shown now (a drag's preview, else the committed value).
fn shown(vcx: &mut VisualTestContext, s: &Entity<ValueControl>) -> f64 {
    vcx.run_until_parked();
    vcx.update(|_, cx| s.read(cx).shown())
}

fn committed(vcx: &mut VisualTestContext, s: &Entity<ValueControl>) -> f64 {
    vcx.run_until_parked();
    vcx.update(|_, cx| s.read(cx).value())
}

fn slider_fine_drag(cx: &mut TestAppContext, vertical: bool) {
    let (s, vcx) = slider(cx, vertical, false);
    let seen = slider_events(vcx, &s);
    let (thumb, len) = on_track(vcx, &s, vertical, 50.0);
    assert_eq!(len, 200.0, "the thumb travels the length less a thumb");
    let far = len / 2.0;
    // A plain drag from the thumb: full speed, previewed, committed once on release.
    vcx.simulate_mouse_down(thumb, MouseButton::Left, NONE);
    vcx.simulate_mouse_move(thumb + toward(vertical, far), MouseButton::Left, NONE);
    assert_eq!(shown(vcx, &s), 100.0);
    assert_eq!(committed(vcx, &s), 50.0, "a drag previews");
    vcx.simulate_mouse_up(thumb + toward(vertical, far), MouseButton::Left, NONE);
    assert_eq!(committed(vcx, &s), 100.0);
    assert_eq!(seen.borrow().len(), 1);
    vcx.update(|_, cx| s.update(cx, |s, cx| s.set_value(50.0, cx)));
    vcx.run_until_parked();
    // An Alt press away from the thumb does not jump, and the same distance moves a tenth.
    let (low, _) = on_track(vcx, &s, vertical, 10.0);
    vcx.simulate_mouse_down(low, MouseButton::Left, ALT);
    assert_eq!(shown(vcx, &s), 50.0, "no jump to the pointer");
    vcx.simulate_mouse_move(low + toward(vertical, far), MouseButton::Left, ALT);
    assert_eq!(shown(vcx, &s), 55.0);
    // Releasing Alt mid-drag keeps the value, then moves at full speed, still relative.
    vcx.simulate_mouse_move(low + toward(vertical, far), MouseButton::Left, NONE);
    assert_eq!(shown(vcx, &s), 55.0);
    vcx.simulate_mouse_move(
        low + toward(vertical, far + len * 0.2),
        MouseButton::Left,
        NONE,
    );
    assert_eq!(shown(vcx, &s), 75.0);
    vcx.simulate_mouse_up(low, MouseButton::Left, NONE);
    assert_eq!(committed(vcx, &s), 75.0);
    // A plain drag that presses Alt midway slows down without a jump.
    let (thumb, _) = on_track(vcx, &s, vertical, 75.0);
    vcx.simulate_mouse_down(thumb, MouseButton::Left, NONE);
    vcx.simulate_mouse_move(thumb - toward(vertical, len * 0.2), MouseButton::Left, NONE);
    assert_eq!(shown(vcx, &s), 55.0);
    vcx.simulate_mouse_move(thumb - toward(vertical, len * 0.2), MouseButton::Left, ALT);
    assert_eq!(shown(vcx, &s), 55.0);
    vcx.simulate_mouse_move(thumb - toward(vertical, len * 0.4), MouseButton::Left, ALT);
    assert_eq!(shown(vcx, &s), 53.0);
    vcx.simulate_mouse_up(thumb, MouseButton::Left, ALT);
    assert_eq!(committed(vcx, &s), 53.0);
}

#[guiraffe_gpui::test]
fn horizontal_slider_alt_drag_is_fine(cx: &mut TestAppContext) {
    slider_fine_drag(cx, false);
}

#[guiraffe_gpui::test]
fn vertical_fader_alt_drag_is_fine(cx: &mut TestAppContext) {
    slider_fine_drag(cx, true);
}

fn slider_reset(cx: &mut TestAppContext, vertical: bool) {
    let (s, vcx) = slider(cx, vertical, false);
    let seen = slider_events(vcx, &s);
    let (p, len) = on_track(vcx, &s, vertical, 90.0);
    vcx.simulate_mouse_down(p, MouseButton::Left, CTRL);
    vcx.simulate_mouse_move(p + toward(vertical, -len / 4.0), MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(p, MouseButton::Left, CTRL);
    assert_eq!(
        committed(vcx, &s),
        30.0,
        "the reset value, not the pointer or the min"
    );
    assert!(
        matches!(seen.borrow().as_slice(), [ValueEvent::Changed(v, _)] if *v == 30.0),
        "{:?}",
        seen.borrow()
    );
    assert_eq!(vcx.update(|_, cx| s.read(cx).reset_value()), 30.0);
    // An ordinary click jumps to the pointer on an absolute slider, and never moves a
    // relative fader.
    vcx.simulate_mouse_down(p, MouseButton::Left, NONE);
    vcx.simulate_mouse_up(p, MouseButton::Left, NONE);
    assert_eq!(committed(vcx, &s), if vertical { 30.0 } else { 90.0 });
}

#[guiraffe_gpui::test]
fn horizontal_slider_control_click_resets(cx: &mut TestAppContext) {
    slider_reset(cx, false);
}

#[guiraffe_gpui::test]
fn vertical_fader_control_click_resets(cx: &mut TestAppContext) {
    slider_reset(cx, true);
}

#[guiraffe_gpui::test]
fn a_disabled_slider_ignores_the_gestures(cx: &mut TestAppContext) {
    let (s, vcx) = slider(cx, false, true);
    let seen = slider_events(vcx, &s);
    let (p, len) = on_track(vcx, &s, false, 90.0);
    vcx.simulate_mouse_down(p, MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(p, MouseButton::Left, CTRL);
    vcx.simulate_mouse_down(p, MouseButton::Left, ALT);
    vcx.simulate_mouse_move(p + toward(false, len / 2.0), MouseButton::Left, ALT);
    vcx.simulate_mouse_up(p, MouseButton::Left, ALT);
    assert_eq!(shown(vcx, &s), 50.0);
    assert!(seen.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn a_mapped_fader_resets_to_its_mapping_default(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let s = ValueControl::new()
            .style(ValueStyle {
                length: Some(200.),
                ..ValueStyle::FADER
            })
            .mapping(ValueMap::new(-60.0, 6.0).default_to(0.0))
            .value(-20.0)
            .build(window, cx);
        built = Some(s.clone());
        Host(vec![s.into()])
    });
    let s = built.expect("built");
    vcx.run_until_parked();
    let (p, _) = on_track(vcx, &s, true, 10.0);
    vcx.simulate_mouse_down(p, MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(p, MouseButton::Left, CTRL);
    assert_eq!(committed(vcx, &s), 0.0);
}

#[guiraffe_gpui::test]
fn slider_double_click_on_the_thumb_resets_with_one_change(cx: &mut TestAppContext) {
    for vertical in [false, true] {
        let (s, vcx) = slider(cx, vertical, false);
        let seen = slider_events(vcx, &s);
        let (thumb, _) = on_track(vcx, &s, vertical, 50.0);
        for count in [1, 2] {
            vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
                position: thumb,
                modifiers: NONE,
                button: MouseButton::Left,
                click_count: count,
                first_mouse: false,
            });
            vcx.simulate_mouse_up(thumb, MouseButton::Left, NONE);
        }
        assert_eq!(committed(vcx, &s), 30.0);
        assert!(
            matches!(seen.borrow().as_slice(), [ValueEvent::Changed(v, _)] if *v == 30.0),
            "{:?}",
            seen.borrow()
        );
    }
}

// --- Number field ----------------------------------------------------------------------

#[guiraffe_gpui::test]
fn number_field_alt_drag_is_fine_and_control_click_resets(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let f = ValueControl::new()
            .style(ValueStyle::NUMBER_FIELD)
            .mapping(ValueMap::new(0.0, 100.0))
            .value(50.0)
            .reset_value(30.0)
            .build(window, cx);
        built = Some(f.clone());
        Host(vec![f.into()])
    });
    let f = built.expect("built");
    vcx.run_until_parked();
    let at = point(px(20.), px(10.));
    // 40 px right: a fifth of the range plain, a fiftieth fine (Alt as Shift).
    for (mods, expected) in [(NONE, 70.0), (ALT, 52.0), (SHIFT, 52.0)] {
        vcx.update(|_, cx| f.update(cx, |f, cx| f.set_value(50.0, cx)));
        vcx.simulate_mouse_down(at, MouseButton::Left, mods);
        vcx.simulate_mouse_move(at + point(px(40.), px(0.)), MouseButton::Left, mods);
        vcx.simulate_mouse_up(at + point(px(40.), px(0.)), MouseButton::Left, mods);
        let v = committed(vcx, &f);
        assert!((v - expected).abs() < 1e-6, "{mods:?}: {v}");
    }
    vcx.simulate_mouse_down(at, MouseButton::Left, CTRL);
    vcx.simulate_mouse_up(at, MouseButton::Left, CTRL);
    assert_eq!(committed(vcx, &f), 30.0);
}

// --- Modulation in every look ------------------------------------------------------------

#[guiraffe_gpui::test]
fn slider_mod_lanes_take_depth_drags(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let s = ValueControl::new()
            .style(ValueStyle {
                length: Some(216.),
                ..ValueStyle::SLIDER
            })
            .mapping(ValueMap::new(0.0, 100.0))
            .value(50.0)
            .modulation_arcs(vec![ModArc::new(0.2, 0.8, guiraffe_gpui::Hsla::default())])
            .build(window, cx);
        built = Some(s.clone());
        Host(vec![s.into()])
    });
    let s = built.expect("built");
    vcx.run_until_parked();
    let seen = slider_events(vcx, &s);
    let (p, _) = on_track(vcx, &s, false, 40.0);
    let lane = p + point(px(0.), px(TrackGeometry::new(216.0, false).lane_offset(0)));
    vcx.simulate_mouse_down(lane, MouseButton::Left, ALT);
    vcx.simulate_mouse_move(lane - point(px(0.), px(20.)), MouseButton::Left, ALT);
    vcx.simulate_mouse_up(lane - point(px(0.), px(20.)), MouseButton::Left, ALT);
    vcx.run_until_parked();
    assert!(
        matches!(
            seen.borrow().as_slice(),
            [
                ValueEvent::ModDepth { arc: 0, delta_normal, .. },
                ValueEvent::ModDepthEnd { arc: 0, .. },
            ] if *delta_normal > 0.0
        ),
        "{:?}",
        seen.borrow()
    );
    assert_eq!(
        committed(vcx, &s),
        50.0,
        "an arc drag never moves the value"
    );
}
