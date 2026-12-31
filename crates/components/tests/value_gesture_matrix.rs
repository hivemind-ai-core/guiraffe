//! #258: the [`GesturePreset::Unified`] gestures, one case matrix across a knob, a
//! horizontal slider, a vertical fader, a number field and an XY pad. Every subject maps
//! 0..=100 with a mapping default of 0, starts at 50 and resets to a configured 30, and moves
//! 0.5 per pixel of a plain drag (0.05 fine), so each case reads the same on every look.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::controls::*;
use guiraffe_components::mapping::ValueMap;
use guiraffe_gpui::test::TestWindowExt as _;
use guiraffe_gpui::{
    AnyView, Context, Entity, Focusable, InteractiveElement, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollHandle,
    StatefulInteractiveElement, Styled, TestAppContext, TouchPhase, VisualTestContext, Window, div,
    point, px,
};

struct Pane {
    view: AnyView,
    scroll: Option<ScrollHandle>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = div().w(px(240.)).h(px(240.)).child(self.view.clone());
        if let Some(scroll) = &self.scroll {
            body.id("pane")
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(div().h(px(500.)))
                .into_any_element()
        } else {
            body.into_any_element()
        }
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

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Knob,
    Slider,
    Fader,
    Field,
    Pad,
}

const ALL: [Kind; 5] = [
    Kind::Knob,
    Kind::Slider,
    Kind::Fader,
    Kind::Field,
    Kind::Pad,
];

#[derive(Clone)]
enum Subject {
    Value(Entity<ValueControl>),
    Pad(Entity<XyPadControl>),
}

struct Mounted<'a> {
    kind: Kind,
    subject: Subject,
    vcx: &'a mut VisualTestContext,
    commits: Rc<RefCell<Vec<Vec<f64>>>>,
}

fn map() -> ValueMap {
    ValueMap::new(0.0, 100.0).default_to(0.0)
}

fn mount(cx: &mut TestAppContext, kind: Kind, disabled: bool) -> Mounted<'_> {
    mount_with(cx, kind, disabled, GesturePreset::Unified)
}

fn mount_with(
    cx: &mut TestAppContext,
    kind: Kind,
    disabled: bool,
    preset: GesturePreset,
) -> Mounted<'_> {
    mount_in(cx, kind, disabled, preset, None)
}

fn mount_in(
    cx: &mut TestAppContext,
    kind: Kind,
    disabled: bool,
    preset: GesturePreset,
    scroll: Option<ScrollHandle>,
) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let subject = match kind {
            Kind::Pad => Subject::Pad(
                XyPadControl::new()
                    .x_mapping(map())
                    .y_mapping(map())
                    .size(200., 200.)
                    .value(50., 50.)
                    .reset_value(30., 30.)
                    .disabled(disabled)
                    .gesture_preset(preset)
                    .build(window, cx),
            ),
            _ => {
                let style = match kind {
                    Kind::Knob => ValueStyle::KNOB,
                    Kind::Slider => ValueStyle {
                        length: Some(216.),
                        ..ValueStyle::SLIDER
                    },
                    Kind::Fader => ValueStyle {
                        length: Some(216.),
                        ..ValueStyle::FADER
                    },
                    _ => ValueStyle::NUMBER_FIELD,
                };
                Subject::Value(
                    ValueControl::new()
                        .style(style)
                        .mapping(map())
                        .value(50.)
                        .reset_value(30.)
                        .disabled(disabled)
                        .gesture_preset(preset)
                        .build(window, cx),
                )
            }
        };
        let view: AnyView = match &subject {
            Subject::Value(e) => e.clone().into(),
            Subject::Pad(e) => e.clone().into(),
        };
        built = Some(subject);
        Pane { view, scroll }
    });
    let subject = built.unwrap_or_else(|| panic!("built"));
    let commits = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = commits.clone();
        match &subject {
            Subject::Value(e) => cx
                .subscribe(e, move |_, ev: &ValueEvent, _| {
                    if let ValueEvent::Changed(v, _) = ev {
                        seen.borrow_mut().push(vec![*v]);
                    }
                })
                .detach(),
            Subject::Pad(e) => cx
                .subscribe(e, move |_, ev, _| {
                    if let XyEvent::Changed { x, y, .. } = ev {
                        seen.borrow_mut().push(vec![*x, *y]);
                    }
                })
                .detach(),
        }
    });
    vcx.run_until_parked();
    Mounted {
        kind,
        subject,
        vcx,
        commits,
    }
}

impl Mounted<'_> {
    /// The committed value (the pad's X).
    fn value(&mut self) -> f64 {
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => e.read(cx).value(),
            Subject::Pad(e) => e.read(cx).value().0,
        })
    }
    /// The committed value on every axis.
    fn values(&mut self) -> Vec<f64> {
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => vec![e.read(cx).value()],
            Subject::Pad(e) => {
                let (x, y) = e.read(cx).value();
                vec![x, y]
            }
        })
    }
    /// The value shown now (a drag's preview; the pad's X).
    fn shown(&mut self) -> f64 {
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => e.read(cx).shown(),
            Subject::Pad(e) => e.read(cx).shown().0,
        })
    }
    fn editing(&mut self) -> bool {
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => e.read(cx).editing(),
            Subject::Pad(e) => e.read(cx).editing(),
        })
    }
    fn dragging(&mut self) -> bool {
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => e.read(cx).dragging(),
            Subject::Pad(e) => e.read(cx).dragging(),
        })
    }
    fn set(&mut self, v: f64) {
        self.vcx.update(|_, cx| match &self.subject {
            Subject::Value(e) => e.update(cx, |c, cx| c.set_value(v, cx)),
            Subject::Pad(e) => e.update(cx, |c, cx| c.set_value(v, v, cx)),
        });
        self.vcx.run_until_parked();
        self.commits.borrow_mut().clear();
    }
    fn commit_count(&self) -> usize {
        self.commits.borrow().len()
    }
    fn focus(&mut self) {
        self.vcx.update(|window, cx| {
            let handle = match &self.subject {
                Subject::Value(e) => e.focus_handle(cx),
                Subject::Pad(e) => e.focus_handle(cx),
            };
            window.focus(&handle, cx);
        });
        self.vcx.run_until_parked();
    }
    fn focused(&mut self) -> bool {
        self.vcx.update(|window, cx| {
            let handle = match &self.subject {
                Subject::Value(e) => e.focus_handle(cx),
                Subject::Pad(e) => e.focus_handle(cx),
            };
            handle.is_focused(window)
        })
    }
    /// Where to press: on the value (the slider's thumb, the pad's puck) so a plain press
    /// moves nothing.
    fn grab(&mut self) -> Point<Pixels> {
        match self.kind {
            Kind::Knob => point(px(20.), px(20.)),
            Kind::Field => point(px(20.), px(10.)),
            Kind::Pad => point(px(100.), px(100.)),
            Kind::Slider | Kind::Fader => {
                let vertical = self.kind == Kind::Fader;
                let Subject::Value(e) = self.subject.clone() else {
                    unreachable!()
                };
                let b = self.vcx.update(|window, cx| {
                    window.render_frame(cx);
                    e.read(cx)
                        .painted_bounds()
                        .unwrap_or_else(|| panic!("painted"))
                });
                let len = f32::from(if vertical {
                    b.size.height
                } else {
                    b.size.width
                });
                let at = TrackGeometry::new(len, vertical).offset_of(0.5);
                if vertical {
                    point(b.center().x, b.bottom() - px(at))
                } else {
                    point(b.left() + px(at), b.center().y)
                }
            }
        }
    }
    /// `d` px towards larger values (the pad: along X).
    fn toward(&self, d: f32) -> Point<Pixels> {
        match self.kind {
            Kind::Knob | Kind::Fader => point(px(0.), px(-d)),
            Kind::Slider | Kind::Field | Kind::Pad => point(px(d), px(0.)),
        }
    }
    fn click(&mut self, at: Point<Pixels>, button: MouseButton, mods: Modifiers, count: usize) {
        self.vcx.simulate_event(MouseDownEvent {
            position: at,
            modifiers: mods,
            button,
            click_count: count,
            first_mouse: false,
        });
        self.vcx.simulate_mouse_up(at, button, mods);
        self.vcx.run_until_parked();
    }
    /// Drag `d` px from the grab point with `mods`; the committed change.
    fn drag(&mut self, d: f32, mods: Modifiers) -> f64 {
        let before = self.value();
        let at = self.grab();
        let to = at + self.toward(d);
        self.vcx.simulate_mouse_down(at, MouseButton::Left, mods);
        self.vcx.simulate_mouse_move(to, MouseButton::Left, mods);
        self.vcx.simulate_mouse_up(to, MouseButton::Left, mods);
        self.value() - before
    }
    fn wheel(&mut self, lines: f32, mods: Modifiers) {
        let at = self.grab();
        self.vcx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., lines)),
            modifiers: mods,
            ..Default::default()
        });
        self.vcx.run_until_parked();
    }
    /// Type `text` (per axis) into the open entry and press Enter.
    fn type_and_enter(&mut self, texts: &[&str]) {
        let subject = self.subject.clone();
        let texts: Vec<String> = texts.iter().map(|t| (*t).to_owned()).collect();
        self.vcx.update(|window, cx| match &subject {
            Subject::Value(e) => {
                let entry = e.read(cx).entry().cloned();
                if let Some(entry) = entry {
                    entry.update(cx, |i, cx| i.set_value(texts[0].clone(), window, cx));
                }
            }
            Subject::Pad(e) => {
                let entry = e.read(cx).entry().map(|(x, y)| (x.clone(), y.clone()));
                if let Some((x, y)) = entry {
                    x.update(cx, |i, cx| i.set_value(texts[0].clone(), window, cx));
                    y.update(cx, |i, cx| i.set_value(texts[1].clone(), window, cx));
                }
            }
        });
        self.vcx.simulate_keystrokes("enter");
        self.vcx.run_until_parked();
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

// --- Fine ------------------------------------------------------------------------------

#[guiraffe_gpui::test]
fn fine_drag_is_shift_or_alt_and_a_tenth_as_far(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        for (mods, expected) in [(NONE, 20.0), (SHIFT, 2.0), (ALT, 2.0)] {
            m.set(50.0);
            let d = m.drag(40., mods);
            assert!(close(d, expected), "{kind:?} {mods:?}: {d}");
            assert_eq!(m.commit_count(), 1, "{kind:?} {mods:?}: one commit");
        }
    }
}

#[guiraffe_gpui::test]
fn changing_modifiers_mid_drag_changes_speed_without_a_jump(cx: &mut TestAppContext) {
    for kind in ALL {
        for fine in [SHIFT, ALT] {
            let mut m = mount(cx, kind, false);
            let at = m.grab();
            let step = |m: &Mounted, d: f32| at + m.toward(d);
            m.vcx.simulate_mouse_down(at, MouseButton::Left, NONE);
            let p = step(&m, 20.);
            m.vcx.simulate_mouse_move(p, MouseButton::Left, NONE);
            assert!(close(m.shown(), 60.0), "{kind:?}: {}", m.shown());
            assert!(close(m.value(), 50.0), "{kind:?}: previews only");
            m.vcx.simulate_mouse_move(p, MouseButton::Left, fine);
            assert!(close(m.shown(), 60.0), "{kind:?} {fine:?}: no jump");
            let p = step(&m, 40.);
            m.vcx.simulate_mouse_move(p, MouseButton::Left, fine);
            assert!(close(m.shown(), 61.0), "{kind:?} {fine:?}: {}", m.shown());
            m.vcx.simulate_mouse_move(p, MouseButton::Left, NONE);
            assert!(close(m.shown(), 61.0), "{kind:?} {fine:?}: no jump back");
            let p = step(&m, 60.);
            m.vcx.simulate_mouse_move(p, MouseButton::Left, NONE);
            m.vcx.simulate_mouse_up(p, MouseButton::Left, NONE);
            assert!(close(m.value(), 71.0), "{kind:?} {fine:?}: {}", m.value());
            assert_eq!(m.commit_count(), 1, "{kind:?}: one commit for the drag");
        }
    }
}

#[guiraffe_gpui::test]
fn pane_scrolls_without_value_commits_until_focused(cx: &mut TestAppContext) {
    for kind in [Kind::Knob, Kind::Slider, Kind::Fader, Kind::Field] {
        let scroll = ScrollHandle::new();
        let mut m = mount_in(
            cx,
            kind,
            false,
            GesturePreset::Unified,
            Some(scroll.clone()),
        );
        // At the top edge a wheel up still belongs to the pane.
        m.wheel(1., NONE);
        assert_eq!(m.commit_count(), 0, "{kind:?}");
        m.focus();
        m.wheel(-1., SHIFT);
        assert!(close(m.value(), 49.9), "{kind:?}");
        assert_eq!(scroll.offset().y, px(0.));
        m.vcx.update(|window, cx| window.blur(cx));
        m.wheel(-1., NONE);
        assert!(scroll.offset().y < px(0.), "{kind:?}");
        assert_eq!(m.commit_count(), 1, "{kind:?}");
    }
}

#[guiraffe_gpui::test]
fn unphased_notches_need_a_pause_before_changing_target(cx: &mut TestAppContext) {
    let mut m = mount(cx, Kind::Knob, false);
    m.vcx.simulate_event(ScrollEvent {
        position: point(px(200.), px(200.)),
        delta: ScrollDelta::Lines(point(0., 1.)),
        ..Default::default()
    });
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 0);
    m.vcx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 1);
}

#[guiraffe_gpui::test]
fn wheel_cannot_pick_up_a_control_mid_gesture(cx: &mut TestAppContext) {
    let mut m = mount(cx, Kind::Field, false);
    m.vcx.simulate_event(ScrollEvent {
        position: point(px(200.), px(200.)),
        touch_phase: TouchPhase::Started,
        delta: ScrollDelta::Pixels(point(px(0.), px(-5.))),
        ..Default::default()
    });
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 0);
    let position = m.grab();
    m.vcx.simulate_event(ScrollEvent {
        position,
        touch_phase: TouchPhase::Started,
        delta: ScrollDelta::Lines(point(0., 1.)),
        ..Default::default()
    });
    assert!(close(m.value(), 51.));
    m.vcx
        .update(|_, cx| set_value_wheel_policy(ValueWheelPolicy::Focused, cx));
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 1);
    m.focus();
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 2);
    m.vcx
        .update(|_, cx| set_value_wheel_policy(ValueWheelPolicy::Disabled, cx));
    m.wheel(1., NONE);
    assert_eq!(m.commit_count(), 2);
}

#[guiraffe_gpui::test]
fn shift_wheel_steps_fine(cx: &mut TestAppContext) {
    // A pad takes no wheel.
    for kind in [Kind::Knob, Kind::Slider, Kind::Fader, Kind::Field] {
        let mut m = mount(cx, kind, false);
        m.wheel(1.0, NONE);
        assert!(close(m.value(), 51.0), "{kind:?}: {}", m.value());
        m.wheel(1.0, SHIFT);
        assert!(close(m.value(), 51.1), "{kind:?}: {}", m.value());
        m.wheel(-1.0, SHIFT);
        assert!(close(m.value(), 51.0), "{kind:?}: {}", m.value());
        assert_eq!(m.commit_count(), 3);
    }
}

#[guiraffe_gpui::test]
fn shift_arrows_step_fine(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        m.focus();
        m.vcx.simulate_keystrokes("right");
        assert!(close(m.value(), 51.0), "{kind:?}: {}", m.value());
        m.vcx.simulate_keystrokes("shift-right");
        assert!(close(m.value(), 51.1), "{kind:?}: {}", m.value());
        m.vcx.simulate_keystrokes("shift-left shift-left");
        assert!(close(m.value(), 50.9), "{kind:?}: {}", m.value());
        assert_eq!(m.commit_count(), 4);
    }
}

#[guiraffe_gpui::test]
fn a_plain_click_anywhere_is_a_no_op(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        let offs: &[f32] = if matches!(kind, Kind::Slider | Kind::Fader | Kind::Pad) {
            &[0., -30., 30.]
        } else {
            &[0.]
        };
        for &d in offs {
            let at = m.grab() + m.toward(d);
            m.click(at, MouseButton::Left, NONE, 1);
            if !matches!(kind, Kind::Slider | Kind::Pad) {
                // Relative looks have no jump: any move is a drag.
                assert_eq!(m.commit_count(), 0, "{kind:?} {d}: no commit");
                continue;
            }
            // On an absolute look, a wobble within the click slop is still a click.
            m.vcx.simulate_mouse_down(at, MouseButton::Left, NONE);
            m.vcx
                .simulate_mouse_move(at + m.toward(3.), MouseButton::Left, NONE);
            assert!(close(m.shown(), 50.0), "{kind:?} {d}: no preview");
            m.vcx.simulate_mouse_up(at, MouseButton::Left, NONE);
            assert_eq!(m.values()[0], 50.0, "{kind:?} {d}");
            assert_eq!(m.commit_count(), 0, "{kind:?} {d}: no commit");
        }
        // Past the slop, an absolute slider and a pad still drag to the pointer.
        if matches!(kind, Kind::Slider | Kind::Pad) {
            let at = m.grab() + m.toward(-30.);
            m.vcx.simulate_mouse_down(at, MouseButton::Left, NONE);
            m.vcx
                .simulate_mouse_move(at + m.toward(10.), MouseButton::Left, NONE);
            m.vcx
                .simulate_mouse_up(at + m.toward(10.), MouseButton::Left, NONE);
            assert!(close(m.value(), 40.0), "{kind:?}: {}", m.value());
            assert_eq!(m.commit_count(), 1);
        }
    }
}

// --- Reset -----------------------------------------------------------------------------

#[guiraffe_gpui::test]
fn control_click_resets_to_the_configured_default_once(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        let at = m.grab();
        m.vcx.simulate_mouse_down(at, MouseButton::Left, CTRL);
        m.vcx.run_until_parked();
        assert!(!m.dragging(), "{kind:?}: no drag");
        let to = at + m.toward(30.);
        m.vcx.simulate_mouse_move(to, MouseButton::Left, CTRL);
        m.vcx.simulate_mouse_up(to, MouseButton::Left, CTRL);
        let reset = if kind == Kind::Pad {
            vec![30.0, 30.0]
        } else {
            vec![30.0]
        };
        assert_eq!(
            m.values(),
            reset,
            "{kind:?}: the reset value, not the initial"
        );
        assert_eq!(*m.commits.borrow(), vec![reset], "{kind:?}: one commit");
    }
}

#[guiraffe_gpui::test]
fn alt_click_resets_at_release_and_alt_drag_stays_fine(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        let at = m.grab();
        m.vcx.simulate_mouse_down(at, MouseButton::Left, ALT);
        assert!(close(m.value(), 50.0), "{kind:?}: nothing at the press");
        // A wobble within the click slop is still a click.
        m.vcx
            .simulate_mouse_move(at + m.toward(2.), MouseButton::Left, ALT);
        m.vcx.simulate_mouse_up(at, MouseButton::Left, ALT);
        assert!(close(m.value(), 30.0), "{kind:?}: {}", m.value());
        assert_eq!(m.commit_count(), 1, "{kind:?}: one commit");
        m.set(50.0);
        let d = m.drag(40., ALT);
        assert!(
            close(d, 2.0),
            "{kind:?}: an Alt-drag is fine, not a reset: {d}"
        );
    }
}

// --- Typed entry -------------------------------------------------------------------------

#[guiraffe_gpui::test]
fn double_click_types_and_never_resets(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        // Off the thumb and the puck: the first click must not jump there.
        let off = if matches!(kind, Kind::Slider | Kind::Fader | Kind::Pad) {
            -30.
        } else {
            0.
        };
        let at = m.grab() + m.toward(off);
        m.click(at, MouseButton::Left, NONE, 1);
        m.click(at, MouseButton::Left, NONE, 2);
        assert!(m.editing(), "{kind:?}: entry opens");
        m.vcx.simulate_keystrokes("escape");
        assert!(!m.editing(), "{kind:?}");
        assert_eq!(m.values()[0], 50.0, "{kind:?}: Cancel leaves the value");
        assert_eq!(m.commit_count(), 0, "{kind:?}: nothing committed");
        m.click(at, MouseButton::Left, NONE, 1);
        m.click(at, MouseButton::Left, NONE, 2);
        assert!(m.editing(), "{kind:?}: entry opens");
        assert!(close(m.value(), 50.0), "{kind:?}: no reset");
        assert_eq!(m.commit_count(), 0);
        m.type_and_enter(&["42", "24"]);
        assert!(!m.editing(), "{kind:?}");
        let expected = if kind == Kind::Pad {
            vec![42.0, 24.0]
        } else {
            vec![42.0]
        };
        assert_eq!(m.values(), expected, "{kind:?}");
        assert_eq!(*m.commits.borrow(), vec![expected], "{kind:?}: one commit");
        assert!(m.focused(), "{kind:?}: focus returns to the control");
    }
}

#[guiraffe_gpui::test]
fn enter_opens_entry_and_escape_cancels(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        m.focus();
        m.vcx.simulate_keystrokes("enter");
        assert!(m.editing(), "{kind:?}: Enter opens entry");
        let subject = m.subject.clone();
        m.vcx.update(|window, cx| match &subject {
            Subject::Value(e) => {
                if let Some(entry) = e.read(cx).entry().cloned() {
                    entry.update(cx, |i, cx| i.set_value("77", window, cx));
                }
            }
            Subject::Pad(e) => {
                if let Some((x, _)) = e.read(cx).entry().map(|(x, y)| (x.clone(), y.clone())) {
                    x.update(cx, |i, cx| i.set_value("77", window, cx));
                }
            }
        });
        m.vcx.simulate_keystrokes("escape");
        assert!(!m.editing(), "{kind:?}: Escape closes entry");
        assert_eq!(m.values()[0], 50.0, "{kind:?}: the value is restored");
        assert_eq!(m.commit_count(), 0, "{kind:?}: Cancel commits nothing");
        assert!(m.focused(), "{kind:?}: focus returns to the control");
    }
}

#[guiraffe_gpui::test]
fn typed_entry_parses_through_the_mapping(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        m.focus();
        m.vcx.simulate_keystrokes("enter");
        // Out of range clamps through the mapping; nonsense keeps entry open.
        m.type_and_enter(&["nonsense", "1"]);
        assert!(m.editing(), "{kind:?}: a parse error keeps entry open");
        assert_eq!(m.commit_count(), 0);
        m.type_and_enter(&["500", "-5"]);
        assert!(!m.editing(), "{kind:?}");
        assert_eq!(m.values()[0], 100.0, "{kind:?}: clamped by the mapping");
        assert_eq!(m.commit_count(), 1);
    }
}

// --- The right-click menu ----------------------------------------------------------------

#[guiraffe_gpui::test]
fn the_right_click_menu_resets_and_types(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, false);
        let at = m.grab();
        m.click(at, MouseButton::Right, NONE, 1);
        // Reset is the first item.
        m.vcx.simulate_keystrokes("down enter");
        assert!(close(m.value(), 30.0), "{kind:?}: {}", m.value());
        assert_eq!(m.commit_count(), 1, "{kind:?}: one commit");
        // A Control-click delivered as a secondary click opens the same menu.
        m.click(at, MouseButton::Right, CTRL, 1);
        m.vcx.simulate_keystrokes("down down enter");
        assert!(m.editing(), "{kind:?}: Type value opens entry");
        m.type_and_enter(&["64", "46"]);
        assert!(close(m.value(), 64.0), "{kind:?}: {}", m.value());
        assert_eq!(m.commit_count(), 2, "{kind:?}");
    }
}

#[guiraffe_gpui::test]
fn keyboard_menu_restores_focus_and_shares_value_actions(cx: &mut TestAppContext) {
    for kind in [Kind::Knob, Kind::Slider, Kind::Fader, Kind::Field] {
        let mut m = mount(cx, kind, false);
        m.focus();
        m.vcx.simulate_keystrokes("shift-f10");
        assert!(!m.focused(), "{kind:?}");
        m.vcx.simulate_keystrokes("escape");
        assert!(m.focused(), "{kind:?}");
        m.vcx.simulate_keystrokes("menu down enter");
        assert!(close(m.value(), 30.), "{kind:?}");
        assert_eq!(m.commit_count(), 1);
        assert!(m.focused(), "{kind:?}");
        m.vcx.simulate_keystrokes("shift-f10 down down enter");
        assert!(m.editing(), "{kind:?}");
    }
}

#[guiraffe_gpui::test]
fn app_can_open_the_mounted_menu_with_its_own_items(cx: &mut TestAppContext) {
    use guiraffe_components::menu::PopupMenuItem;
    cx.update(guiraffe_components::init);
    let invoked = Rc::new(std::cell::Cell::new(false));
    let seen = invoked.clone();
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let value = ValueControl::new()
            .style(ValueStyle::KNOB)
            .gesture_preset(GesturePreset::Unified)
            .menu_items(move |menu, _, _| {
                let seen = seen.clone();
                menu.item(PopupMenuItem::new("Inspect").on_click(move |_, _, _| seen.set(true)))
            })
            .build(window, cx);
        built = Some(value.clone());
        Pane {
            view: value.into(),
            scroll: None,
        }
    });
    let value = built.unwrap_or_else(|| panic!("built"));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.blur(cx);
        assert!(value.update(cx, |v, cx| v.open_menu(window, cx)));
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("down down down enter");
    assert!(invoked.get());
    vcx.update(|window, cx| {
        assert!(value.focus_handle(cx).is_focused(window));
        value.update(cx, |v, cx| {
            v.set_disabled(true, cx);
            assert!(!v.open_menu(window, cx));
            v.set_disabled(false, cx);
            v.set_gesture_preset(GesturePreset::Classic, cx);
            assert!(!v.open_menu(window, cx));
        });
    });
}

// --- Disabled ----------------------------------------------------------------------------

#[guiraffe_gpui::test]
fn a_disabled_control_ignores_every_gesture(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount(cx, kind, true);
        let at = m.grab();
        m.click(at, MouseButton::Left, CTRL, 1);
        m.click(at, MouseButton::Left, ALT, 1);
        m.click(at, MouseButton::Left, NONE, 1);
        m.click(at, MouseButton::Left, NONE, 2);
        assert_eq!(m.drag(40., SHIFT), 0.0, "{kind:?}");
        m.wheel(1.0, SHIFT);
        m.wheel(1.0, NONE);
        m.focus();
        m.vcx.simulate_keystrokes("enter");
        m.click(at, MouseButton::Right, NONE, 1);
        m.vcx.simulate_keystrokes("down enter");
        assert!(!m.editing(), "{kind:?}");
        assert_eq!(m.values()[0], 50.0, "{kind:?}");
        assert_eq!(m.commit_count(), 0, "{kind:?}");
    }
}

// --- Opt-in ------------------------------------------------------------------------------

#[guiraffe_gpui::test]
fn classic_controls_keep_their_gestures(cx: &mut TestAppContext) {
    for kind in ALL {
        let mut m = mount_with(cx, kind, false, GesturePreset::Classic);
        let at = m.grab();
        // No menu, no typed entry: Enter changes nothing (a field still types on Enter).
        m.click(at, MouseButton::Right, NONE, 1);
        assert!(close(m.value(), 50.0), "{kind:?}");
        if kind != Kind::Field {
            m.focus();
            m.vcx.simulate_keystrokes("enter");
            assert!(!m.editing(), "{kind:?}");
        }
        // An Alt-click is a (no-op) fine drag, not a reset.
        m.click(at, MouseButton::Left, ALT, 1);
        assert!(close(m.value(), 50.0), "{kind:?}");
        // A double-click resets (a field types instead).
        m.click(at, MouseButton::Left, NONE, 2);
        if kind == Kind::Field {
            assert!(m.editing());
        } else {
            assert_eq!(m.values()[0], 30.0, "{kind:?}");
        }
        if kind != Kind::Pad {
            // A Shift-wheel steps plainly.
            m.set(50.0);
            m.wheel(1.0, SHIFT);
            let expected = if kind == Kind::Field { 50.0 } else { 51.0 };
            assert!(close(m.value(), expected), "{kind:?}: {}", m.value());
        }
    }
}

#[guiraffe_gpui::test]
fn modulation_arcs_keep_their_gestures_first(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let s = ValueControl::new()
            .style(ValueStyle {
                length: Some(216.),
                ..ValueStyle::SLIDER
            })
            .mapping(map())
            .value(50.0)
            .reset_value(30.0)
            .gesture_preset(GesturePreset::Unified)
            .modulation_arcs(vec![ModArc::new(0.2, 0.8, guiraffe_gpui::Hsla::default())])
            .build(window, cx);
        built = Some(s.clone());
        Pane {
            view: s.into(),
            scroll: None,
        }
    });
    let s = built.unwrap_or_else(|| panic!("built"));
    vcx.run_until_parked();
    let seen = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(&s, move |_, e: &ValueEvent, _| {
            // Hover is covered in value_hover.rs.
            if !matches!(e, ValueEvent::Hover(_)) {
                seen.borrow_mut().push(*e)
            }
        })
        .detach();
    });
    let b = vcx.update(|window, cx| {
        window.render_frame(cx);
        s.read(cx)
            .painted_bounds()
            .unwrap_or_else(|| panic!("painted"))
    });
    let g = TrackGeometry::new(216.0, false);
    let lane = point(
        b.left() + px(g.offset_of(0.4)),
        b.center().y + px(g.lane_offset(0)),
    );
    // An Alt-click on the arc is the arc's, never a reset.
    vcx.simulate_mouse_down(lane, MouseButton::Left, ALT);
    vcx.simulate_mouse_up(lane, MouseButton::Left, ALT);
    vcx.run_until_parked();
    assert!(
        seen.borrow()
            .iter()
            .all(|e| !matches!(e, ValueEvent::Changed(..))),
        "{:?}",
        seen.borrow()
    );
    assert_eq!(vcx.update(|_, cx| s.read(cx).value()), 50.0);
}

// --- Observation under the menu ----------------------------------------------------------

/// Mount one control by element id under `preset` and read its observed facts.
fn observed(
    cx: &mut TestAppContext,
    kind: Kind,
    preset: GesturePreset,
) -> Option<(Option<guiraffe_gpui::Role>, Option<String>)> {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let view: AnyView = match kind {
            Kind::Pad => XyPadControl::new()
                .x_mapping(map())
                .y_mapping(map())
                .value(50., 50.)
                .label("Mix")
                .element_id("subject")
                .gesture_preset(preset)
                .build(window, cx)
                .into(),
            _ => {
                let style = match kind {
                    Kind::Knob => ValueStyle::KNOB,
                    Kind::Slider => ValueStyle::SLIDER,
                    Kind::Fader => ValueStyle {
                        length: Some(200.),
                        ..ValueStyle::FADER
                    },
                    _ => ValueStyle::NUMBER_FIELD,
                };
                ValueControl::new()
                    .style(style)
                    .mapping(map())
                    .value(50.)
                    .label("Mix")
                    .element_id("subject")
                    .gesture_preset(preset)
                    .build(window, cx)
                    .into()
            }
        };
        Pane { view, scroll: None }
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find("subject")
            .map(|s| (s.role(), s.label().map(str::to_owned)))
    })
}

#[guiraffe_gpui::test]
fn unified_controls_keep_their_id_role_and_label_under_the_menu(cx: &mut TestAppContext) {
    use guiraffe_gpui::Role;
    for kind in ALL {
        let (role, label) = match kind {
            Kind::Pad => (Role::Slider, "Mix: X 50, Y 50"),
            Kind::Field => (Role::SpinButton, "Mix: 50"),
            _ => (Role::Slider, "Mix: 50"),
        };
        let facts = observed(cx, kind, GesturePreset::Unified);
        assert_eq!(
            facts,
            Some((Some(role), Some(label.to_owned()))),
            "{kind:?}: the control itself is observed, once, under its own id"
        );
    }
    // Classic is unchanged: the field is observed as before, with the same facts.
    assert_eq!(
        observed(cx, Kind::Field, GesturePreset::Classic),
        Some((Some(Role::SpinButton), Some("Mix: 50".to_owned())))
    );
}
