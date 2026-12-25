//! Issue 280: plot handles (the unified value gestures in world units, one tab stop with
//! virtual focus items and a keyboard-only ring) and a typed-value popover anchored to a
//! handle (Popover::anchor_point) that keeps its Select open and returns focus to the handle.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::kit::popover::Popover;
use guiraffe_components::select::{Select, SelectState};
use guiraffe_geometry::axis::{Axis, ValueRange};
use guiraffe_gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    Modifiers, MouseButton, ParentElement, Pixels, Point, Render, Styled, TestAppContext,
    TestSupportExt, VisualTestContext, Window, div, point, prelude::FluentBuilder as _, px, size,
    test::TestWindowExt,
};
use guiraffe_timeline::{
    PlotHandle, PlotHandleEvent, PlotHandlesState, plot::PlotSurface, plot_handles::HandleDrag,
};

type Log = Rc<RefCell<Vec<PlotHandleEvent>>>;

/// World 0..100 across 200 px, 0..10 up 100 px: x = 2 px per unit, y = 10 px per unit.
fn plot() -> PlotSurface {
    let mut p = PlotSurface::new(Axis::new(0., 100., 200.));
    p.range = Some(ValueRange::new(0., 10., 100.));
    p
}

/// A at local (50, 50), B at (150, 20), C at (100, 80): Tab order A, C, B.
fn start_positions() -> Vec<(u64, (f64, f64))> {
    vec![(1, (25., 5.)), (2, (75., 8.)), (3, (50., 2.))]
}

fn handles_of(positions: &[(u64, (f64, f64))]) -> Vec<PlotHandle> {
    positions
        .iter()
        .map(|(k, at)| PlotHandle::new(*k, *at, format!("Band {k}")))
        .collect()
}

struct Host {
    handles: Entity<PlotHandlesState>,
    positions: Vec<(u64, (f64, f64))>,
    editing: Option<u64>,
    select: Entity<SelectState>,
    before: FocusHandle,
    renders: guiraffe_test::render::RenderCounter,
    keys: Rc<RefCell<Vec<String>>>,
}

impl Host {
    fn write(&mut self, key: u64, at: (f64, f64), cx: &mut Context<Self>) {
        if let Some(p) = self.positions.iter_mut().find(|(k, _)| *k == key) {
            p.1 = at;
        }
        let handles = handles_of(&self.positions);
        self.handles.update(cx, |h, cx| h.set_handles(handles, cx));
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        let anchor = self.editing.and_then(|k| self.handles.read(cx).anchor(k));
        let host = cx.weak_entity();
        let select = self.select.clone();
        let keys = self.keys.clone();
        div()
            .size_full()
            .on_key_down(move |e: &guiraffe_gpui::KeyDownEvent, _, _| {
                keys.borrow_mut().push(e.keystroke.key.clone())
            })
            .child(
                div()
                    .id("plot")
                    .relative()
                    .w(px(200.))
                    .h(px(100.))
                    .child(self.handles.clone())
                    .when_some(anchor, |d, p| {
                        d.child(
                            Popover::new("type-value")
                                .anchor_point(p)
                                .open(true)
                                .on_open_change(move |open, _, cx| {
                                    if !*open {
                                        host.update(cx, |h, cx| {
                                            h.editing = None;
                                            cx.notify();
                                        })
                                        .ok();
                                    }
                                })
                                .content(move |_, _, _| {
                                    div()
                                        .id("type-content")
                                        .test_support()
                                        .w(px(180.))
                                        .p_2()
                                        .child(
                                            div()
                                                .id("response")
                                                .test_support()
                                                .w(px(160.))
                                                .child(Select::new(&select).w(px(160.))),
                                        )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id("before")
                    .test_support()
                    .track_focus(&self.before)
                    .absolute()
                    .top(px(300.))
                    .left(px(10.))
                    .w(px(20.))
                    .h(px(20.)),
            )
            .child(
                div()
                    .id("outside")
                    .test_support()
                    .absolute()
                    .top(px(500.))
                    .left(px(500.))
                    .w(px(30.))
                    .h(px(30.)),
            )
    }
}

struct Mounted<'a> {
    host: Entity<Host>,
    handles: Entity<PlotHandlesState>,
    log: Log,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    mount_with(cx, plot(), start_positions())
}

fn mount_with(
    cx: &mut TestAppContext,
    surface: PlotSurface,
    positions: Vec<(u64, (f64, f64))>,
) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_core::apply(Default::default(), cx);
        guiraffe_components::init(cx);
        guiraffe_timeline::init(cx);
    });
    let log: Log = Rc::default();
    let mut parts = None;
    let (host, vcx) = cx.add_window_view(|window, cx| {
        let handles = PlotHandlesState::new(&surface, cx);
        handles.update(cx, |h, cx| h.set_handles(handles_of(&positions), cx));
        let l = log.clone();
        cx.subscribe(&handles, move |host: &mut Host, _, e, cx| {
            l.borrow_mut().push(e.clone());
            match e {
                PlotHandleEvent::Move { key, at, .. } => host.write(*key, *at, cx),
                PlotHandleEvent::Cancel { key, start } => host.write(*key, *start, cx),
                PlotHandleEvent::TypeValue { key } => {
                    host.editing = Some(*key);
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        let select = SelectState::builder()
            .options(["Bell", "Shelf", "Cut", "Notch"])
            .build(window, cx);
        parts = Some(handles.clone());
        Host {
            handles,
            positions,
            editing: None,
            select,
            before: cx.focus_handle().tab_stop(true),
            renders: guiraffe_test::render::RenderCounter::new(),
            keys: Rc::default(),
        }
    });
    vcx.simulate_resize(size(px(800.), px(600.)));
    // Focus listeners (Tab into the plot) need an active window.
    vcx.update(|w, _| w.activate_window());
    vcx.run_until_parked();
    let handles = parts.unwrap_or_else(|| panic!("mounted"));
    Mounted {
        host,
        handles,
        log,
        vcx,
    }
}

fn mods(shift: bool, alt: bool, control: bool) -> Modifiers {
    Modifiers {
        shift,
        alt,
        control,
        ..Default::default()
    }
}

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn position(m: &mut Mounted, key: u64) -> (f64, f64) {
    m.vcx.update(|_, cx| {
        m.host
            .read(cx)
            .positions
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, at)| *at)
            .unwrap_or_default()
    })
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

/// Begin/End/Cancel only, in order.
fn brackets(log: &Log) -> Vec<&'static str> {
    log.borrow()
        .iter()
        .filter_map(|e| match e {
            PlotHandleEvent::Begin { .. } => Some("begin"),
            PlotHandleEvent::End { .. } => Some("end"),
            PlotHandleEvent::Cancel { .. } => Some("cancel"),
            _ => None,
        })
        .collect()
}

#[guiraffe_gpui::test]
fn a_drag_moves_the_handle_in_world_units_inside_one_begin_end_pair(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(70., 40.), Some(MouseButton::Left), none);
    m.vcx
        .simulate_mouse_move(p(90., 30.), Some(MouseButton::Left), none);
    m.vcx
        .simulate_mouse_up(p(90., 30.), MouseButton::Left, none);
    // +40 px right is +20 units, 20 px up is +2 units.
    assert!(
        near(position(&mut m, 1), (45., 7.)),
        "{:?}",
        position(&mut m, 1)
    );
    assert_eq!(brackets(&m.log), ["begin", "end"]);
    assert!(m.log.borrow().iter().any(|e| matches!(
        e,
        PlotHandleEvent::Begin {
            key: 1,
            secondary: false
        }
    )));
    let focused = m.vcx.update(|_, cx| m.handles.read(cx).focused(cx));
    assert_eq!(focused, Some(1), "a press focuses the handle");

    // Dragging past the edge clamps to the visible plot.
    m.vcx
        .simulate_mouse_down(p(90., 30.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(700., -300.), Some(MouseButton::Left), none);
    m.vcx
        .simulate_mouse_up(p(700., -300.), MouseButton::Left, none);
    assert!(near(position(&mut m, 1), (100., 10.)));
    assert_eq!(brackets(&m.log), ["begin", "end", "begin", "end"]);
}

#[guiraffe_gpui::test]
fn shift_is_fine_and_re_anchors_without_a_jump(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let none = Modifiers::default();
    let shift = mods(true, false, false);
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(70., 50.), Some(MouseButton::Left), none);
    let plain = position(&mut m, 1);
    assert!(near(plain, (35., 5.)));
    // Pressing Shift at the same pointer moves nothing; then 40 px is 2 units, not 20.
    m.vcx.simulate_modifiers_change(shift);
    assert!(near(position(&mut m, 1), plain));
    m.vcx
        .simulate_mouse_move(p(110., 50.), Some(MouseButton::Left), shift);
    assert!(
        near(position(&mut m, 1), (37., 5.)),
        "{:?}",
        position(&mut m, 1)
    );
    m.vcx
        .simulate_mouse_up(p(110., 50.), MouseButton::Left, shift);
    let fine_moves = m
        .log
        .borrow()
        .iter()
        .filter(|e| matches!(e, PlotHandleEvent::Move { fine: true, .. }))
        .count();
    assert!(fine_moves > 0);
}

#[guiraffe_gpui::test]
fn alt_drag_is_the_secondary_axis_and_alt_or_ctrl_click_resets(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let alt = mods(false, true, false);
    m.vcx
        .simulate_mouse_down(p(150., 20.), MouseButton::Left, alt);
    m.vcx
        .simulate_mouse_move(p(150., 0.), Some(MouseButton::Left), alt);
    m.vcx.simulate_mouse_up(p(150., 0.), MouseButton::Left, alt);
    assert!(
        near(position(&mut m, 2), (75., 8.)),
        "an Alt-drag leaves the position"
    );
    let offsets: Vec<f64> = m
        .log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            PlotHandleEvent::Secondary { key: 2, offset, .. } => Some(*offset),
            _ => None,
        })
        .collect();
    assert_eq!(offsets.last().copied(), Some(20.), "20 px up");
    assert!(m.log.borrow().iter().any(|e| matches!(
        e,
        PlotHandleEvent::Begin {
            key: 2,
            secondary: true
        }
    )));
    assert_eq!(brackets(&m.log), ["begin", "end"]);

    m.log.borrow_mut().clear();
    for modifiers in [alt, mods(false, false, true)] {
        m.vcx
            .simulate_mouse_down(p(100., 80.), MouseButton::Left, modifiers);
        m.vcx
            .simulate_mouse_up(p(101., 80.), MouseButton::Left, modifiers);
    }
    let resets = m
        .log
        .borrow()
        .iter()
        .filter(|e| matches!(e, PlotHandleEvent::Reset { key: 3 }))
        .count();
    assert_eq!(resets, 2, "Alt-click and Ctrl-click reset at release");
    assert!(brackets(&m.log).is_empty(), "a click starts no undo group");
}

#[guiraffe_gpui::test]
fn escape_cancels_a_drag_and_restores_the_start(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(100., 80.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(160., 30.), Some(MouseButton::Left), none);
    assert!(!near(position(&mut m, 3), (50., 2.)));
    m.vcx.simulate_keystrokes("escape");
    m.vcx
        .simulate_mouse_up(p(160., 30.), MouseButton::Left, none);
    assert!(near(position(&mut m, 3), (50., 2.)));
    assert_eq!(brackets(&m.log), ["begin", "cancel"]);
    let drag = m.vcx.update(|_, cx| m.handles.read(cx).drag());
    assert_eq!(drag, None);
}

#[guiraffe_gpui::test]
fn native_menu_resolves_the_pressed_handle_before_release(cx: &mut TestAppContext) {
    let m = mount(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    m.vcx.update(|_, cx| {
        m.handles.update(cx, |h, cx| {
            h.set_context_menu(
                Some(Rc::new(move |key, menu, _, _| {
                    log.borrow_mut().push(key);
                    menu.item(guiraffe_components::kit::menu::PopupMenuItem::new(
                        "Reset point",
                    ))
                })),
                cx,
            )
        })
    });
    m.vcx.run_until_parked();
    m.vcx
        .simulate_mouse_down(p(150., 20.), MouseButton::Right, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(&*seen.borrow(), &[Some(2)]);
}

#[guiraffe_gpui::test]
fn picking_a_handle_menu_item_keeps_the_enclosing_popover_open(cx: &mut TestAppContext) {
    struct Editor(Entity<PlotHandlesState>);
    impl Render for Editor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let handles = self.0.clone();
            div().size_full().child(
                Popover::new("editor")
                    .anchor_point(p(10., 10.))
                    .default_open(true)
                    .appearance(false)
                    .content(move |_, _, _| {
                        div()
                            .id("nested-plot")
                            .test_support()
                            .w(px(200.))
                            .h(px(100.))
                            .child(handles.clone())
                    }),
            )
        }
    }
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_core::apply(Default::default(), cx);
        guiraffe_components::init(cx);
        guiraffe_timeline::init(cx);
    });
    let picked = Rc::new(std::cell::Cell::new(None));
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let handles = PlotHandlesState::new(&plot(), cx);
        let picked = picked.clone();
        handles.update(cx, |h, cx| {
            h.set_handles(handles_of(&start_positions()), cx);
            h.set_context_menu(
                Some(Rc::new(move |key, menu, _, _| {
                    let picked = picked.clone();
                    menu.item(
                        guiraffe_components::kit::menu::PopupMenuItem::new("Reset point")
                            .on_click(move |_, _, _| picked.set(key)),
                    )
                })),
                cx,
            );
        });
        Editor(handles)
    });
    vcx.run_until_parked();
    let at = vcx.update(|w, _| w.find("nested-plot").bounds().origin) + p(150., 20.);
    vcx.simulate_mouse_down(at, MouseButton::Right, Default::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Default::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.render_frame(cx);
        let (_, bounds) = guiraffe_components::kit::base::OverlayNode::surfaces(w, cx)
            .into_iter()
            .find(|(depth, _)| *depth == 1)
            .expect("nested menu");
        w.drag(bounds.center(), bounds.center(), cx);
    });
    vcx.run_until_parked();
    assert_eq!(picked.get(), Some(2));
    assert!(vcx.update(|w, _| w.try_find("nested-plot").is_some()));
}

#[guiraffe_gpui::test]
fn wheel_right_click_and_keys_reach_the_host(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p(52., 49.),
        delta: guiraffe_gpui::ScrollDelta::Lines(point(0., 1.)),
        ..guiraffe_gpui::ScrollEvent::default()
    });
    m.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p(5., 5.),
        delta: guiraffe_gpui::ScrollDelta::Lines(point(0., 1.)),
        ..guiraffe_gpui::ScrollEvent::default()
    });
    m.vcx
        .simulate_mouse_down(p(150., 20.), MouseButton::Right, Modifiers::default());
    m.vcx
        .simulate_mouse_up(p(150., 20.), MouseButton::Right, Modifiers::default());
    m.vcx.simulate_keystrokes("shift-up enter");
    let log = m.log.borrow().clone();
    let wheels: Vec<_> = log
        .iter()
        .filter(|e| matches!(e, PlotHandleEvent::Wheel { .. }))
        .collect();
    assert_eq!(
        wheels,
        [&PlotHandleEvent::Wheel {
            key: 1,
            lines: 1.,
            fine: false
        }],
        "only a wheel over a handle"
    );
    assert!(
        log.iter()
            .any(|e| matches!(e, PlotHandleEvent::ContextMenu { key: 2, .. }))
    );
    assert!(log.contains(&PlotHandleEvent::Step {
        key: 2,
        x: 0,
        y: 1,
        fine: true
    }));
    assert!(log.contains(&PlotHandleEvent::TypeValue { key: 2 }));
    let _ = &mut m;
}

#[guiraffe_gpui::test]
fn tab_walks_the_handles_and_the_ring_shows_only_for_keyboard_focus(cx: &mut TestAppContext) {
    let m = mount(cx);
    let ring = |m: &mut Mounted| {
        m.vcx
            .update(|window, cx| m.handles.read(cx).focus_ring(window, cx))
    };
    // A press focuses a handle without a ring.
    m.vcx
        .simulate_mouse_down(p(150., 20.), MouseButton::Left, Modifiers::default());
    m.vcx
        .simulate_mouse_up(p(150., 20.), MouseButton::Left, Modifiers::default());
    let mut m = m;
    assert_eq!(
        m.vcx.update(|_, cx| m.handles.read(cx).focused(cx)),
        Some(2)
    );
    assert_eq!(ring(&mut m), None, "no ring after a press");

    // From the element before the plot: Tab enters on the first handle, then walks by x.
    let before = m.vcx.update(|_, cx| m.host.read(cx).before.clone());
    m.vcx.update(|window, cx| {
        m.handles.update(cx, |h, cx| h.focus(None, cx));
        before.focus(window, cx);
    });
    m.vcx.run_until_parked();
    // The window root's Tab (gpui-base Root, not mounted here): a key, then focus_next.
    m.vcx.simulate_keystrokes("a");
    m.vcx.update(|window, cx| {
        window.focus_next(cx);
        // Focus-in listeners run when the frame is drawn.
        window.render_frame(cx);
    });
    m.vcx.run_until_parked();
    let mut walk = vec![ring(&mut m)];
    for _ in 0..2 {
        m.vcx.simulate_keystrokes("tab");
        walk.push(ring(&mut m));
    }
    assert_eq!(walk, [Some(1), Some(3), Some(2)], "reading order, ringed");
    m.vcx.simulate_keystrokes("shift-tab");
    assert_eq!(ring(&mut m), Some(3));
    // Past the last handle, Tab leaves the plot.
    m.vcx.simulate_keystrokes("tab tab");
    let plot_focused = m
        .vcx
        .update(|window, cx| m.handles.read(cx).focus_handle(cx).is_focused(window));
    assert!(!plot_focused, "Tab past the last handle leaves the plot");
    assert_eq!(ring(&mut m), None);
}

#[guiraffe_gpui::test]
fn the_anchored_popover_opens_at_the_handle_keeps_its_select_and_returns_focus(
    cx: &mut TestAppContext,
) {
    let mut m = mount(cx);
    let open = |m: &mut Mounted| {
        m.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("type-content").is_some()
        })
    };
    // Double-click types: the popover opens beside handle 1 at (50, 50).
    let none = Modifiers::default();
    m.vcx.simulate_click(p(50., 50.), none);
    m.vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
        position: p(50., 50.),
        modifiers: none,
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    m.vcx.simulate_event(guiraffe_gpui::MouseUpEvent {
        position: p(50., 50.),
        modifiers: none,
        button: MouseButton::Left,
        click_count: 2,
    });
    m.vcx.run_until_parked();
    assert!(
        m.log
            .borrow()
            .contains(&PlotHandleEvent::TypeValue { key: 1 })
    );
    assert!(open(&mut m), "the popover opens");
    let content = m
        .vcx
        .update(|window, _| window.find("type-content").bounds());
    let (dx, dy) = (
        f32::from(content.origin.x) - 50.,
        f32::from(content.origin.y) - 50.,
    );
    // The content sits inside the surface's padding, below the point by the theme offset.
    assert!(
        (0. ..=16.).contains(&dx) && (0. ..=20.).contains(&dy),
        "anchored at the handle: {content:?}"
    );

    // Picking from the Select inside keeps it open (#279).
    m.vcx.update(|window, cx| window.click("input", cx));
    m.vcx.run_until_parked();
    let list = m.vcx.update(|window, cx| {
        window.render_frame(cx);
        guiraffe_components::kit::base::OverlayNode::surfaces(window, cx)
            .into_iter()
            .find(|(depth, _)| *depth == 1)
            .map(|(_, bounds)| bounds)
    });
    let list = list.unwrap_or_else(|| panic!("the Select list opens"));
    let at = point(
        list.origin.x + px(30.),
        list.origin.y + list.size.height - px(16.),
    );
    assert!(!content.contains(&at));
    m.vcx.update(|window, cx| window.drag(at, at, cx));
    m.vcx.run_until_parked();
    assert!(open(&mut m), "a Select pick keeps the popover");

    // Escape closes it and focus returns to the plot, on handle 1.
    m.vcx.simulate_keystrokes("escape");
    m.vcx.run_until_parked();
    assert!(!open(&mut m), "Escape closes it");
    let (plot_focused, focused) = m.vcx.update(|window, cx| {
        let h = m.handles.read(cx);
        (h.focus_handle(cx).is_focused(window), h.focused(cx))
    });
    assert!(plot_focused, "focus returns to the plot");
    assert_eq!(focused, Some(1), "on the handle");

    // Enter reopens it; a press outside closes it.
    m.vcx.simulate_keystrokes("enter");
    m.vcx.run_until_parked();
    assert!(open(&mut m), "Enter types too");
    m.vcx.update(|window, cx| window.click("outside", cx));
    m.vcx.run_until_parked();
    assert!(!open(&mut m), "a press outside closes it");
    let editing = m.vcx.update(|_, cx| m.host.read(cx).editing);
    assert_eq!(editing, None, "on_open_change(false) reached the host");
}

#[test]
fn pure_drag_maps_pixels_to_world_and_clamps() {
    let view = guiraffe_timeline::plot_handles::plot_transform(
        Axis::new(0., 100., 200.),
        None,
        Some(ValueRange::new(0., 10., 100.)),
        200.,
        100.,
    );
    let mut d = HandleDrag::begin(1, (25., 5.), (50., 50.), &Default::default(), &view);
    assert!(!d.secondary);
    match d.update((60., 40.), &Default::default()) {
        guiraffe_timeline::plot_handles::DragStep::Move { at, fine } => {
            assert!(!fine);
            assert!(near(at, (30., 6.)), "{at:?}");
        }
        other => panic!("{other:?}"),
    }
}

#[guiraffe_gpui::test]
fn hovering_a_handle_re_renders_the_handles_not_the_host(cx: &mut TestAppContext) {
    let m = mount(cx);
    let renders = m.vcx.update(|_, cx| m.host.read(cx).renders.clone());
    m.vcx
        .simulate_mouse_move(p(5., 5.), None, Modifiers::default());
    let before = renders.get();
    m.vcx
        .simulate_mouse_move(p(50., 50.), None, Modifiers::default());
    m.vcx
        .simulate_mouse_move(p(52., 51.), None, Modifiers::default());
    m.vcx
        .simulate_mouse_move(p(5., 5.), None, Modifiers::default());
    let hovered = m.vcx.update(|_, cx| m.handles.read(cx).hovered(cx));
    assert_eq!(hovered, None);
    assert_eq!(renders.get(), before, "hover is the handles' view's own");
}

#[guiraffe_gpui::test]
fn handles_on_a_frequency_plot_sit_on_the_grid_lines_and_drag_in_hertz(cx: &mut TestAppContext) {
    use guiraffe_timeline::{
        FrequencyGrid, Layer,
        plot::{
            PlotContext, Primitive,
            frequency::{frequency_plot, hz_to_x, x_to_hz},
        },
    };
    let surface = frequency_plot(20., 20_000., -12., 12.);
    let hz = [100., 1000., 10_000.];
    let positions: Vec<_> = (1..=3u64)
        .zip(hz)
        .map(|(k, f)| (k, (hz_to_x(f), 0.)))
        .collect();
    let mut m = mount_with(cx, surface.clone(), positions);

    // Where the grid draws those frequencies on this 200 × 100 plot.
    let x = surface.x_axis(200.);
    let context = PlotContext {
        x,
        y: surface.range.map(|mut r| {
            r.height = 100.;
            r
        }),
        height: 100.,
        row_height: 1.,
        row_offset: 0.,
        header: false,
    };
    let mut grid = Vec::new();
    FrequencyGrid::default().prepaint(&context, &mut grid);
    for (key, f) in (1..=3u64).zip(hz) {
        let line = x.x(hz_to_x(f)).round();
        assert!(
            grid.iter().any(|c| matches!(c,
                Primitive::Line { from, to, .. } if from.0 == line && to.0 == line)),
            "the grid marks {f} Hz at {line}"
        );
        let centre = m
            .vcx
            .update(|_, cx| m.handles.read(cx).anchor(key))
            .unwrap_or_else(|| panic!("handle {key} laid out"));
        assert!(
            (f64::from(f32::from(centre.x)) - line).abs() <= 0.5,
            "{f} Hz: handle at {centre:?}, grid at {line}"
        );
        assert!((f32::from(centre.y) - 50.).abs() < 0.01, "0 dB mid-height");
    }

    // Drag the 1 kHz handle 20 px right and 25 px up: an octave-and-a-bit, +6 dB.
    let centre = m
        .vcx
        .update(|_, cx| m.handles.read(cx).anchor(2))
        .unwrap_or_else(|| panic!("laid out"));
    let (cx0, cy0) = (f32::from(centre.x), f32::from(centre.y));
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(cx0, cy0), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(cx0 + 20., cy0 - 25.), Some(MouseButton::Left), none);
    m.vcx
        .simulate_mouse_up(p(cx0 + 20., cy0 - 25.), MouseButton::Left, none);
    let (wx, db) = position(&mut m, 2);
    let expected = x_to_hz(hz_to_x(1000.) + 20. * x.scale);
    assert!(
        (x_to_hz(wx) - expected).abs() < 1e-6 * expected,
        "{} Hz, expected {expected}",
        x_to_hz(wx)
    );
    assert!((db - 6.).abs() < 1e-9, "{db} dB");
}

// --- Issue 284 -------------------------------------------------------------------------

fn set_handles(m: &mut Mounted, handles: Vec<PlotHandle>) {
    m.vcx.update(|_, cx| {
        m.handles.update(cx, |h, cx| h.set_handles(handles, cx));
    });
    m.vcx.run_until_parked();
}

fn events<T>(log: &Log, f: impl Fn(&PlotHandleEvent) -> Option<T>) -> Vec<T> {
    log.borrow().iter().filter_map(f).collect()
}

#[guiraffe_gpui::test]
fn hover_changes_are_reported(cx: &mut TestAppContext) {
    let m = mount(cx);
    let none = Modifiers::default();
    m.vcx.simulate_mouse_move(p(5., 5.), None, none);
    m.vcx.simulate_mouse_move(p(50., 50.), None, none);
    m.vcx.simulate_mouse_move(p(51., 50.), None, none);
    m.vcx.simulate_mouse_move(p(150., 20.), None, none);
    m.vcx.simulate_mouse_move(p(5., 5.), None, none);
    let hovers = events(&m.log, |e| match e {
        PlotHandleEvent::Hover { key } => Some(*key),
        _ => None,
    });
    assert_eq!(hovers, [Some(1), Some(2), None]);
}

#[guiraffe_gpui::test]
fn the_fine_mode_slows_drags_wheel_and_arrows_without_shift(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .update(|_, cx| m.handles.update(cx, |h, cx| h.set_fine(true, cx)));
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(90., 50.), Some(MouseButton::Left), none);
    // 40 px plain would be 20 units; fine is 2.
    assert!(
        near(position(&mut m, 1), (27., 5.)),
        "{:?}",
        position(&mut m, 1)
    );
    // Turning it off mid-drag re-anchors: no jump, then full speed.
    m.vcx
        .update(|_, cx| m.handles.update(cx, |h, cx| h.set_fine(false, cx)));
    m.vcx
        .simulate_mouse_move(p(90., 50.), Some(MouseButton::Left), none);
    assert!(near(position(&mut m, 1), (27., 5.)));
    m.vcx
        .simulate_mouse_move(p(100., 50.), Some(MouseButton::Left), none);
    assert!(
        near(position(&mut m, 1), (32., 5.)),
        "{:?}",
        position(&mut m, 1)
    );
    m.vcx
        .simulate_mouse_up(p(100., 50.), MouseButton::Left, none);

    m.vcx
        .update(|_, cx| m.handles.update(cx, |h, cx| h.set_fine(true, cx)));
    m.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p(150., 20.),
        delta: guiraffe_gpui::ScrollDelta::Lines(point(0., 1.)),
        ..guiraffe_gpui::ScrollEvent::default()
    });
    m.vcx.simulate_keystrokes("up");
    let log = m.log.borrow().clone();
    assert!(
        log.iter()
            .any(|e| matches!(e, PlotHandleEvent::Wheel { fine: true, .. }))
    );
    assert!(
        log.iter()
            .any(|e| matches!(e, PlotHandleEvent::Step { fine: true, .. }))
    );
}

#[guiraffe_gpui::test]
fn per_handle_size_hollow_style_and_tooltip(cx: &mut TestAppContext) {
    use guiraffe_core::Size;
    use guiraffe_timeline::plot_handles::HandleStyle;
    let mut m = mount(cx);
    set_handles(
        &mut m,
        vec![
            PlotHandle::new(1, (25., 5.), "Corner").tooltip("1.0 kHz"),
            PlotHandle::new(2, (75., 8.), "Curve")
                .size(Size::Xs)
                .style(HandleStyle::Hollow),
        ],
    );
    let none = Modifiers::default();
    // Xs hovers at 12 px: 7 px from the centre misses it, Md's 16 px would hit.
    m.vcx.simulate_mouse_move(p(157., 20.), None, none);
    assert_eq!(m.vcx.update(|_, cx| m.handles.read(cx).hovered(cx)), None);
    m.vcx.simulate_mouse_move(p(155., 20.), None, none);
    assert_eq!(
        m.vcx.update(|_, cx| m.handles.read(cx).hovered(cx)),
        Some(2)
    );
    let tip = |m: &mut Mounted| {
        m.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("plot-handle-tooltip").map(|t| t.bounds())
        })
    };
    assert_eq!(tip(&mut m), None, "handle 2 has no tooltip");
    m.vcx.simulate_mouse_move(p(57., 50.), None, none);
    let bounds = tip(&mut m).unwrap_or_else(|| panic!("the tooltip shows"));
    // Anchored at the handle's x (it snaps into the window when there is no room above).
    assert!(
        (f32::from(bounds.origin.x) - 50.).abs() <= 1.,
        "at the handle: {bounds:?}"
    );
    // Dragging hides it.
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(70., 50.), Some(MouseButton::Left), none);
    assert_eq!(tip(&mut m), None);
    m.vcx
        .simulate_mouse_up(p(70., 50.), MouseButton::Left, none);
}

#[guiraffe_gpui::test]
fn escape_during_an_empty_area_drag_is_reported(cx: &mut TestAppContext) {
    let m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(10., 90.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(40., 70.), Some(MouseButton::Left), none);
    m.vcx.simulate_keystrokes("escape");
    m.vcx
        .simulate_mouse_up(p(40., 70.), MouseButton::Left, none);
    let phases = events(&m.log, |e| match e {
        PlotHandleEvent::AreaDrag { phase, start, .. } => Some((*phase, *start)),
        _ => None,
    });
    use guiraffe_timeline::plot_handles::AreaDragPhase::*;
    let kinds: Vec<_> = phases.iter().map(|(ph, _)| *ph).collect();
    assert_eq!(kinds.first(), Some(&Begin));
    assert_eq!(kinds.last(), Some(&Cancel), "{kinds:?}");
    assert!(!kinds.contains(&End));
    assert_eq!(phases[0].1, p(10., 90.));
    assert!(brackets(&m.log).is_empty(), "no handle gesture");
}

#[guiraffe_gpui::test]
fn home_and_end_reach_the_host(cx: &mut TestAppContext) {
    let m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(150., 20.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_up(p(150., 20.), MouseButton::Left, none);
    m.vcx.simulate_keystrokes("home end");
    let focused = m.vcx.update(|_, cx| m.handles.read(cx).focused(cx));
    assert_eq!(focused, Some(2), "Home/End no longer move focus");
    let keys = m.vcx.update(|_, cx| m.host.read(cx).keys.clone());
    assert_eq!(
        *keys.borrow(),
        ["home", "end"],
        "they propagate to the host"
    );
}

#[guiraffe_gpui::test]
fn the_wheel_line_size_is_configurable(cx: &mut TestAppContext) {
    let m = mount(cx);
    m.vcx
        .update(|_, cx| m.handles.update(cx, |h, _| h.set_wheel_line_px(16.)));
    m.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p(50., 50.),
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.), px(32.))),
        ..guiraffe_gpui::ScrollEvent::default()
    });
    let lines = events(&m.log, |e| match e {
        PlotHandleEvent::Wheel { lines, .. } => Some(*lines),
        _ => None,
    });
    assert_eq!(lines, [2.]);
}

#[guiraffe_gpui::test]
fn a_press_is_reported_on_its_frame_and_a_still_click_after_it(cx: &mut TestAppContext) {
    let m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    let pressed = events(&m.log, |e| match e {
        PlotHandleEvent::Press { key, position, .. } => Some((*key, *position)),
        _ => None,
    });
    assert_eq!(pressed, [(Some(1), p(50., 50.))], "before any move");
    m.vcx
        .simulate_mouse_up(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_down(p(10., 10.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_up(p(10., 10.), MouseButton::Left, none);
    let clicks = events(&m.log, |e| match e {
        PlotHandleEvent::Click { key, .. } => Some(*key),
        PlotHandleEvent::Press { key, .. } => Some(key.map(|k| k + 100)),
        _ => None,
    });
    assert_eq!(
        clicks,
        [Some(101), Some(1), None, None],
        "press, click; empty too"
    );
    assert!(brackets(&m.log).is_empty(), "a still click begins no drag");
}

#[guiraffe_gpui::test]
fn a_locked_handle_moves_along_one_axis(cx: &mut TestAppContext) {
    use guiraffe_core::AxisLock;
    let mut m = mount(cx);
    set_handles(
        &mut m,
        vec![PlotHandle::new(1, (25., 5.), "Pick").lock(AxisLock::LockY)],
    );
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx
        .simulate_mouse_move(p(90., 20.), Some(MouseButton::Left), none);
    m.vcx
        .simulate_mouse_up(p(90., 20.), MouseButton::Left, none);
    assert!(
        near(position(&mut m, 1), (45., 5.)),
        "{:?}",
        position(&mut m, 1)
    );
    // Vertical arrows are let go; horizontal ones step.
    set_handles(
        &mut m,
        vec![PlotHandle::new(1, (45., 5.), "Pick").lock(AxisLock::LockY)],
    );
    m.log.borrow_mut().clear();
    m.vcx.simulate_keystrokes("up right");
    let steps = events(&m.log, |e| match e {
        PlotHandleEvent::Step { x, y, .. } => Some((*x, *y)),
        _ => None,
    });
    assert_eq!(steps, [(1, 0)]);
}

/// Every Press ends in exactly one terminal event (review of #284).
fn terminals(log: &Log) -> Vec<&'static str> {
    events(log, |e| match e {
        PlotHandleEvent::Press { .. } => Some("press"),
        PlotHandleEvent::Click { .. } => Some("click"),
        PlotHandleEvent::PressCancel { .. } => Some("press-cancel"),
        PlotHandleEvent::Begin { .. } => Some("begin"),
        PlotHandleEvent::End { .. } => Some("end"),
        PlotHandleEvent::Cancel { .. } => Some("cancel"),
        PlotHandleEvent::AreaDrag { phase, .. } => match phase {
            guiraffe_timeline::plot_handles::AreaDragPhase::Begin => Some("area-begin"),
            guiraffe_timeline::plot_handles::AreaDragPhase::End => Some("area-end"),
            guiraffe_timeline::plot_handles::AreaDragPhase::Cancel => Some("area-cancel"),
            guiraffe_timeline::plot_handles::AreaDragPhase::Update => None,
        },
        _ => None,
    })
}

#[guiraffe_gpui::test]
fn escape_before_the_threshold_sends_press_cancel(cx: &mut TestAppContext) {
    let m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Left, none);
    m.vcx.simulate_keystrokes("escape");
    m.vcx
        .simulate_mouse_up(p(50., 50.), MouseButton::Left, none);
    assert_eq!(terminals(&m.log), ["press", "press-cancel"]);
    assert!(m.log.borrow().contains(&PlotHandleEvent::PressCancel {
        key: Some(1),
        position: p(50., 50.),
        button: MouseButton::Left
    }));
}

#[guiraffe_gpui::test]
fn a_right_drag_on_a_handle_is_an_area_drag_that_ends(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let none = Modifiers::default();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Right, none);
    m.vcx
        .simulate_mouse_move(p(80., 40.), Some(MouseButton::Right), none);
    m.vcx
        .simulate_mouse_up(p(80., 40.), MouseButton::Right, none);
    assert_eq!(terminals(&m.log), ["press", "area-begin", "area-end"]);
    let keys = events(&m.log, |e| match e {
        PlotHandleEvent::AreaDrag { key, .. } => Some(*key),
        _ => None,
    });
    assert!(keys.iter().all(|k| *k == Some(1)), "{keys:?}");
    assert!(
        near(position(&mut m, 1), (25., 5.)),
        "the handle did not move"
    );
    // Escape ends a right drag with an area cancel.
    m.log.borrow_mut().clear();
    m.vcx
        .simulate_mouse_down(p(50., 50.), MouseButton::Right, none);
    m.vcx
        .simulate_mouse_move(p(80., 40.), Some(MouseButton::Right), none);
    m.vcx.simulate_keystrokes("escape");
    m.vcx
        .simulate_mouse_up(p(80., 40.), MouseButton::Right, none);
    assert_eq!(terminals(&m.log), ["press", "area-begin", "area-cancel"]);
}

#[guiraffe_gpui::test]
fn minimum_hit_diameter_changes_hits_and_virtual_bounds(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let side = |m: &mut Mounted<'_>| {
        m.vcx.update(|_, cx| {
            m.handles.read(cx).canvas().read(cx).items()[0]
                .bounds
                .size
                .width
        })
    };
    let original = side(&mut m);
    assert!(original < px(24.));
    m.vcx.update(|_, cx| {
        m.handles
            .update(cx, |h, cx| h.set_min_hit_diameter(24., cx))
    });
    m.vcx.run_until_parked();
    assert_eq!(side(&mut m), px(24.));
    for (x, key) in [(62.1, None), (61.9, Some(1))] {
        m.vcx
            .simulate_mouse_down(p(x, 50.), MouseButton::Left, Default::default());
        assert!(
            m.log.borrow().iter().rev().find_map(|e| match e {
                PlotHandleEvent::Press { key, .. } => Some(*key),
                _ => None,
            }) == Some(key)
        );
        m.vcx
            .simulate_mouse_up(p(x, 50.), MouseButton::Left, Default::default());
    }
    m.vcx
        .update(|_, cx| m.handles.update(cx, |h, cx| h.set_min_hit_diameter(0., cx)));
    assert_eq!(side(&mut m), original);
}

#[test]
fn plot_grid_snaps_and_bypasses_without_losing_travel() {
    use guiraffe_geometry::snap::{Snap, Snap2};
    use guiraffe_timeline::plot_handles::{DragStep, plot_transform};
    let view = plot_transform(
        Axis::new(0., 100., 200.),
        None,
        Some(ValueRange::new(0., 10., 100.)),
        200.,
        100.,
    );
    let mut drag = HandleDrag::begin(1, (25., 5.), (50., 50.), &Default::default(), &view)
        .with_snap(Snap2 {
            x: Snap::every(10.),
            y: Snap::every(2.),
        });
    for (shift, expected) in [(false, (30., 6.)), (true, (32., 5.6)), (false, (30., 6.))] {
        let DragStep::Move { at, .. } = drag.update(
            (64., 44.),
            &guiraffe_core::Modifiers {
                shift,
                ..Default::default()
            },
        ) else {
            panic!()
        };
        assert!(near(at, expected), "{at:?}");
    }
}
