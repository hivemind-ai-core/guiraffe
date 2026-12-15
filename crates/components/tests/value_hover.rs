//! `ValueEvent::Hover`: every look reports the pointer entering and leaving, beside its
//! built-in tooltip, and a drag behaves exactly as without a listener.
#![allow(clippy::unwrap_used, reason = "test assertions")]
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::controls::{ValueControl, ValueEvent, ValueStyle};
use guiraffe_components::mapping::ValueMap;
use guiraffe_gpui::{
    AnyView, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, PlatformInput, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

struct Host(Vec<AnyView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Each control in its own 100 px row from the top left.
        div()
            .w(px(200.))
            .flex()
            .flex_col()
            .children(self.0.iter().map(|v| div().h(px(100.)).child(v.clone())))
    }
}

fn mount<'a>(
    cx: &'a mut TestAppContext,
    styles: &[ValueStyle],
) -> (Vec<Entity<ValueControl>>, &'a mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = Vec::new();
    let (_, vcx) = cx.add_window_view(|window, cx| {
        for (i, style) in styles.iter().enumerate() {
            built.push(
                ValueControl::new()
                    .mapping(ValueMap::new(0.0, 1.0))
                    .value(0.5)
                    .label("Level")
                    .style(ValueStyle {
                        length: Some(80.),
                        ..*style
                    })
                    .path(format!("hover/{i}"))
                    .build(window, cx),
            );
        }
        Host(built.iter().map(|e| e.clone().into()).collect())
    });
    // The test pointer starts at (0, 0), over the first control: park it outside.
    vcx.simulate_mouse_move(point(px(199.), px(399.)), None, Modifiers::default());
    vcx.run_until_parked();
    (built, vcx)
}

fn hovers(vcx: &mut VisualTestContext, control: &Entity<ValueControl>) -> Rc<RefCell<Vec<bool>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(control, move |_, e: &ValueEvent, _| {
            if let ValueEvent::Hover(over) = e {
                seen.borrow_mut().push(*over);
            }
        })
        .detach();
    });
    seen
}

fn centre(
    vcx: &mut VisualTestContext,
    c: &Entity<ValueControl>,
) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
    vcx.update(|_, cx| c.read(cx).painted_bounds())
        .map(|b| b.center())
        .unwrap_or(point(px(10.), px(10.)))
}

#[guiraffe_gpui::test]
fn every_look_reports_enter_and_leave(cx: &mut TestAppContext) {
    let styles = [
        ValueStyle::KNOB,
        ValueStyle::SLIDER,
        ValueStyle::FADER,
        ValueStyle::NUMBER_FIELD,
    ];
    let (controls, vcx) = mount(cx, &styles);
    let none = Modifiers::default();
    for (i, c) in controls.iter().enumerate() {
        let seen = hovers(vcx, c);
        // Fields paint no dial or track: aim inside their row's top left.
        let at = if i == 3 {
            point(px(12.), px(312.))
        } else {
            centre(vcx, c)
        };
        vcx.simulate_mouse_move(at, None, none);
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| c.read(cx).hovered()), "look {i} hovered");
        vcx.simulate_mouse_move(point(px(199.), px(399.)), None, none);
        vcx.run_until_parked();
        assert!(!vcx.update(|_, cx| c.read(cx).hovered()));
        assert_eq!(*seen.borrow(), [true, false], "look {i}");
    }
}

#[guiraffe_gpui::test]
fn hover_clears_on_window_exit_without_an_intervening_frame(cx: &mut TestAppContext) {
    let (controls, vcx) = mount(cx, &[ValueStyle::KNOB]);
    let knob = &controls[0];
    let seen = hovers(vcx, knob);
    let position = centre(vcx, knob);
    vcx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        assert!(knob.read(cx).hovered());
        window.dispatch_event(
            PlatformInput::MouseExited(MouseExitEvent {
                position: point(px(-1.), px(-1.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        assert!(!knob.read(cx).hovered());
    });
    assert_eq!(*seen.borrow(), [true, false]);
}

#[guiraffe_gpui::test]
fn release_reaches_the_knob_before_the_press_repaints(cx: &mut TestAppContext) {
    let (controls, vcx) = mount(cx, &[ValueStyle::KNOB]);
    let knob = &controls[0];
    let position = centre(vcx, knob);
    vcx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        assert!(knob.read(cx).dragging());
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        assert!(!knob.read(cx).dragging());
    });
}

#[guiraffe_gpui::test]
fn hover_leaves_the_drag_and_capture_alone(cx: &mut TestAppContext) {
    let (controls, vcx) = mount(cx, &[ValueStyle::FADER]);
    let fader = &controls[0];
    let seen = hovers(vcx, fader);
    let none = Modifiers::default();
    let at = centre(vcx, fader);
    vcx.simulate_mouse_move(at, None, none);
    vcx.simulate_mouse_down(at, MouseButton::Left, none);
    vcx.run_until_parked();
    // Drag up and far outside the control: the capture keeps the drag.
    let up = point(at.x + px(150.), at.y - px(40.));
    vcx.simulate_mouse_move(up, MouseButton::Left, none);
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| fader.read(cx).dragging()));
    vcx.simulate_mouse_up(up, MouseButton::Left, none);
    vcx.run_until_parked();
    assert!(!vcx.update(|_, cx| fader.read(cx).dragging()));
    // A relative fader of 80 px: 64 px usable, so 40 px up from 0.5 reaches the top.
    let v = vcx.update(|_, cx| fader.read(cx).value());
    assert!((v - 1.0).abs() < 1e-9, "dragged to the top, got {v}");
    assert_eq!(seen.borrow().first(), Some(&true));
    assert_eq!(seen.borrow().last(), Some(&false), "left after release");
}
