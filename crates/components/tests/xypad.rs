//! XY pad: pointer, keyboard and bus agree; a drag is one batch; grid snap and Shift fine;
//! double-click resets; each axis is its own bind target; host writes never emit; the live
//! overlay repaints without a pad render.
use guiraffe_core::live::LivePublisher;
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::controls::*;
use guiraffe_components::mapping::{Unit, ValueMap};
use guiraffe_core::protocol::{
    Action, ActionBus, ActionError, ControlId, Group, Interceptor, Outcome, Source, names,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{
    App, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    TestAppContext, VisualTestContext, Window, div, point, px,
};

struct Host(Entity<XyPadControl>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The pad's top-left sits at (0, 0); it is 200 × 100.
        div().child(self.0.clone())
    }
}

#[derive(Default)]
struct Log {
    groups: RefCell<usize>,
}

impl Interceptor for Log {
    fn before(
        &self,
        _: ControlId,
        _: &Action,
        _: Source,
        _: &Window,
        _: &App,
    ) -> Result<(), ActionError> {
        Ok(())
    }
    fn after(
        &self,
        _: ControlId,
        _: &Action,
        _: Source,
        _: &Result<Outcome, ActionError>,
        _: &Window,
        _: &App,
    ) {
    }
    fn begin_group(&self, _: Group, _: &Window, _: &App) {
        *self.groups.borrow_mut() += 1;
    }
}

type Seen = Rc<RefCell<Vec<XyEvent>>>;

fn mount_with(
    cx: &mut TestAppContext,
    grid: Option<XyGrid>,
) -> (Entity<XyPadControl>, Seen, Rc<Log>, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let pad = XyPadControl::new()
            .x_mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent).default_to(0.5))
            .y_mapping(ValueMap::new(-1.0, 1.0).decimals(2).default_to(0.0))
            .size(200.0, 100.0)
            .grid(grid)
            .label("Mix")
            .path("synth/mix")
            .build(window, cx);
        built = Some(pad.clone());
        Host(pad)
    });
    let pad = built.expect("built");
    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(&pad, move |_, e: &XyEvent, _| seen.borrow_mut().push(*e))
            .detach();
    });
    let log = Rc::new(Log::default());
    vcx.update(|window, cx| ActionBus::add_interceptor(log.clone(), window, cx));
    vcx.run_until_parked();
    (pad, seen, log, vcx)
}

fn bus(vcx: &mut VisualTestContext, path: &str, name: &'static str, payload: Value) {
    vcx.update(|window, cx| {
        let id = ControlId::lookup(path, cx).expect("registered");
        let action = Action {
            name: name.into(),
            payload,
        };
        let _ = ActionBus::dispatch(id, &action, Source::Mcp, window, cx);
    });
}

fn value(vcx: &mut VisualTestContext, pad: &Entity<XyPadControl>) -> (f64, f64) {
    vcx.update(|_, cx| pad.read(cx).value())
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

#[guiraffe_gpui::test]
fn a_drag_jumps_previews_and_commits_one_batch(cx: &mut TestAppContext) {
    let (pad, seen, log, vcx) = mount_with(cx, None);
    let none = Modifiers::default();
    vcx.simulate_mouse_down(point(px(50.), px(25.)), MouseButton::Left, none);
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(pad.read(cx).dragging());
        assert!(
            close(pad.read(cx).shown(), (0.25, 0.5)),
            "jumps to the press"
        );
    });
    for x in [80., 120., 150.] {
        vcx.simulate_mouse_move(point(px(x), px(75.)), MouseButton::Left, none);
        vcx.run_until_parked();
    }
    assert!(seen.borrow().is_empty(), "a drag previews without emitting");
    vcx.simulate_mouse_up(point(px(150.), px(75.)), MouseButton::Left, none);
    vcx.run_until_parked();
    assert_eq!(*log.groups.borrow(), 1, "one batch, one undo step");
    let v = value(vcx, &pad);
    assert!(close(v, (0.75, -0.5)), "{v:?}");
    assert_eq!(
        *seen.borrow(),
        [XyEvent::Changed {
            x: v.0,
            y: v.1,
            source: Source::Pointer
        }]
    );
}

#[guiraffe_gpui::test]
fn shift_drags_fine_from_the_puck(cx: &mut TestAppContext) {
    let (pad, _, _, vcx) = mount_with(cx, None);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    // Defaults put the puck at (0.5, 0.0) = travel (0.5, 0.5); a fine press doesn't jump.
    vcx.simulate_mouse_down(point(px(10.), px(10.)), MouseButton::Left, shift);
    vcx.simulate_mouse_move(point(px(110.), px(10.)), MouseButton::Left, shift);
    vcx.simulate_mouse_up(point(px(110.), px(10.)), MouseButton::Left, shift);
    vcx.run_until_parked();
    let v = value(vcx, &pad);
    // 100 px of 200 is half the travel; fine is a tenth of that.
    assert!(close(v, (0.55, 0.0)), "{v:?}");
}

#[guiraffe_gpui::test]
fn grid_snaps_drags_and_nudges(cx: &mut TestAppContext) {
    let (pad, _, _, vcx) = mount_with(cx, Some(XyGrid::new(4, 4)));
    let none = Modifiers::default();
    vcx.simulate_mouse_down(point(px(60.), px(30.)), MouseButton::Left, none);
    vcx.simulate_mouse_up(point(px(60.), px(30.)), MouseButton::Left, none);
    vcx.run_until_parked();
    // (0.3, 0.7) travel snaps to (0.25, 0.75).
    assert!(close(value(vcx, &pad), (0.25, 0.5)));
    vcx.update(|window, cx| {
        window.focus(
            &guiraffe_gpui::Focusable::focus_handle(pad.read(cx), cx),
            cx,
        )
    });
    vcx.simulate_keystrokes("right up");
    assert!(close(value(vcx, &pad), (0.5, 1.0)));
    vcx.simulate_keystrokes("shift-left");
    assert!(
        close(value(vcx, &pad), (0.475, 1.0)),
        "fine: a tenth of a cell"
    );
}

#[guiraffe_gpui::test]
fn keyboard_and_bus_agree_and_double_click_resets(cx: &mut TestAppContext) {
    let (pad, seen, _, vcx) = mount_with(cx, None);
    vcx.update(|window, cx| {
        window.focus(
            &guiraffe_gpui::Focusable::focus_handle(pad.read(cx), cx),
            cx,
        )
    });
    vcx.simulate_keystrokes("right down");
    let by_key = value(vcx, &pad);
    assert!(by_key.0 > 0.5 && by_key.1 < 0.0, "{by_key:?}");
    bus(vcx, "synth/mix", names::SET_VALUE, Value::Null);
    bus(
        vcx,
        "synth/mix",
        names::SET_VALUE,
        guiraffe_components::controls::xy_payload(0.5, 0.0),
    );
    bus(vcx, "synth/mix/x", names::INCREMENT, Value::Null);
    bus(vcx, "synth/mix/y", names::DECREMENT, Value::Null);
    assert!(close(value(vcx, &pad), by_key), "bus steps match keys");
    let sources: Vec<_> = seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            XyEvent::Changed { source, .. } => Some(*source),
            _ => None,
        })
        .collect();
    assert_eq!(
        sources,
        [
            Source::Keyboard,
            Source::Keyboard,
            Source::Mcp,
            Source::Mcp,
            Source::Mcp
        ]
    );
    vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
        position: point(px(10.), px(10.)),
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    vcx.run_until_parked();
    assert!(close(value(vcx, &pad), (0.5, 0.0)), "back to the defaults");
}

#[guiraffe_gpui::test]
fn axes_are_bind_targets_and_host_writes_never_emit(cx: &mut TestAppContext) {
    let (pad, seen, _, vcx) = mount_with(cx, None);
    bus(vcx, "synth/mix/x", names::SET_VALUE, Value::Num(0.2));
    assert!(close(value(vcx, &pad), (0.2, 0.0)));
    assert_eq!(seen.borrow().len(), 1);
    vcx.update(|_, cx| pad.update(cx, |p, cx| p.set_value(9.0, -0.25, cx)));
    vcx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1, "host writes never emit");
    vcx.update(|window, cx| {
        let x = ControlId::lookup("synth/mix/x", cx).expect("x");
        let snap = ActionBus::query(x, window, cx).expect("x snapshot");
        assert_eq!(snap.value, Some(Value::Num(1.0)), "clamped");
        assert_eq!(snap.label.as_deref(), Some("Mix: X 100%"));
        let y = ControlId::lookup("synth/mix/y", cx).expect("y");
        let snap = ActionBus::query(y, window, cx).expect("y snapshot");
        assert_eq!(snap.value, Some(Value::Num(-0.25)));
        let id = ControlId::lookup("synth/mix", cx).expect("pad");
        let snap = ActionBus::query(id, window, cx).expect("pad snapshot");
        assert_eq!(snap.value, Some(xy_payload(1.0, -0.25)));
        assert_eq!(snap.label.as_deref(), Some("Mix: X 100%, Y -0.25"));
    });
    vcx.update(|_, cx| pad.update(cx, |p, cx| p.set_disabled(true, cx)));
    bus(vcx, "synth/mix/x", names::SET_VALUE, Value::Num(0.2));
    let none = Modifiers::default();
    vcx.simulate_mouse_down(point(px(10.), px(10.)), MouseButton::Left, none);
    vcx.simulate_mouse_up(point(px(10.), px(10.)), MouseButton::Left, none);
    vcx.run_until_parked();
    assert!(close(value(vcx, &pad), (1.0, -0.25)), "disabled: no edits");
}

#[guiraffe_gpui::test]
fn the_live_overlay_updates_without_a_pad_render(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let pad = XyPadControl::new().trail(2).build(window, cx);
        built = Some(pad.clone());
        Host(pad)
    });
    let pad = built.expect("built");
    let live = vcx.update(|_, cx| pad.update(cx, |p, cx| p.live_cell(cx)));
    vcx.run_until_parked();
    let notified = Rc::new(std::cell::Cell::new(0));
    vcx.update(|_, cx| {
        let n = notified.clone();
        cx.observe(&pad, move |_, _| n.set(n.get() + 1)).detach();
    });
    for v in [0.1, 0.4, 0.9] {
        live.set(Some([v, 1.0 - v]));
        let views = vcx.update(|_, cx| LivePublisher::publish(cx));
        assert_eq!(views, 1, "only the overlay is notified");
        vcx.run_until_parked();
    }
    assert_eq!(notified.get(), 0, "the pad itself is never notified");
    let trail = vcx.update(|_, cx| pad.read(cx).live_trail(cx));
    assert_eq!(trail, [(0.1, 0.9), (0.4, 0.6)]);
    vcx.update(|_, cx| pad.update(cx, |p, cx| p.set_live(None, cx)));
    vcx.update(|_, cx| LivePublisher::publish(cx));
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| pad.read(cx).live_travel(cx)), None);
    assert!(vcx.update(|_, cx| pad.read(cx).live_trail(cx)).is_empty());
}

#[guiraffe_gpui::test]
fn a_pad_built_later_mounts_its_axes(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let pad = cx.update(|cx| XyPadControl::new().path("later/pad").build_later(cx));
    let p = pad.clone();
    let (_, vcx) = cx.add_window_view(move |_, _| Host(p));
    vcx.run_until_parked();
    bus(vcx, "later/pad/y", names::SET_VALUE, Value::Num(0.75));
    assert!(close(value(vcx, &pad), (0.0, 0.75)));
}
