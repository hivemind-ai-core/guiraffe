//! Canvas (issues 21 and 22): hover per item, drags with a threshold, cursors, one undo
//! step per drag through a store, virtual items on the bus and in the accessibility tree.
use std::{cell::RefCell, rc::Rc, time::Instant};

use guiraffe_components::canvas::{Canvas, CanvasEvent, CanvasState, VirtualItem, canvas_item_id};
use guiraffe_core::{
    protocol::{Action, ActionBus, ActionError, Capabilities, Outcome, Source, names},
    widget_value::Value,
};
use guiraffe_gpui::{
    Bounds, Context, CursorStyle, Entity, Focusable, IntoElement, Modifiers, MouseButton,
    ParentElement, Pixels, Point, Render, Role, Styled, TestAppContext, VisualTestContext, Window,
    div, point, px, size,
    test::{TestQueryExt, TestWindowExt},
};
use guiraffe_state::{Event, Fx, Store};
use guiraffe_test::render::RenderCounter;

/// Two 40×40 cells side by side at (0,0) and (50,0), local to the canvas.
fn cell_at(p: Point<Pixels>) -> Option<u32> {
    let (x, y) = (f32::from(p.x), f32::from(p.y));
    if !(0. ..40.).contains(&y) {
        return None;
    }
    if (0. ..40.).contains(&x) {
        Some(0)
    } else if (50. ..90.).contains(&x) {
        Some(1)
    } else {
        None
    }
}

struct Host {
    state: Entity<CanvasState<u32>>,
    renders: RenderCounter,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().size_full().p(px(10.)).child(
            Canvas::new("grid", &self.state, cx)
                .hit_test(cell_at)
                .cursor(|item, dragging| match (item, dragging) {
                    (_, true) => CursorStyle::ClosedHand,
                    (Some(_), false) => CursorStyle::PointingHand,
                    (None, false) => CursorStyle::Arrow,
                })
                .w(px(200.))
                .h(px(100.)),
        )
    }
}

type Log = Rc<RefCell<Vec<CanvasEvent<u32>>>>;

fn mount(
    cx: &mut TestAppContext,
) -> (
    Entity<CanvasState<u32>>,
    RenderCounter,
    Log,
    &mut VisualTestContext,
) {
    cx.update(guiraffe_components::init);
    let log: Log = Rc::default();
    let renders = RenderCounter::new();
    let r = renders.clone();
    let l = log.clone();
    let mut state = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let s = CanvasState::<u32>::new(cx);
        cx.subscribe(&s, move |_, _, e: &CanvasEvent<u32>, _| {
            l.borrow_mut().push(e.clone())
        })
        .detach();
        state = Some(s.clone());
        Host {
            state: s,
            renders: r,
        }
    });
    vcx.simulate_resize(size(px(400.), px(200.)));
    vcx.run_until_parked();
    let state = state.unwrap_or_else(|| panic!("mounted"));
    (state, renders, log, vcx)
}

/// Window position of a local canvas point (the canvas sits at (10, 10)).
fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(10. + x), px(10. + y))
}

fn local(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

#[guiraffe_gpui::test]
fn hover_reports_item_changes_and_moving_within_an_item_rerenders_nothing(cx: &mut TestAppContext) {
    let (_, renders, log, vcx) = mount(cx);
    vcx.simulate_mouse_move(at(5., 5.), None, Modifiers::default());
    let after_enter = renders.get();
    vcx.simulate_mouse_move(at(20., 20.), None, Modifiers::default());
    vcx.simulate_mouse_move(at(30., 10.), None, Modifiers::default());
    assert_eq!(
        renders.get(),
        after_enter,
        "moves within cell 0 re-render nothing"
    );
    vcx.simulate_mouse_move(at(60., 10.), None, Modifiers::default());
    vcx.simulate_mouse_move(at(150., 80.), None, Modifiers::default());
    let hovers: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::Hover(h) => Some((h.left, h.entered)),
            _ => None,
        })
        .collect();
    assert_eq!(
        hovers,
        [(None, Some(0)), (Some(0), Some(1)), (Some(1), None)]
    );
}

#[guiraffe_gpui::test]
fn a_short_press_clicks_and_a_long_one_drags_in_local_coordinates(cx: &mut TestAppContext) {
    let (_, _, log, vcx) = mount(cx);
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(at(7., 6.), Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(at(7., 6.), MouseButton::Left, Modifiers::default());
    let clicks: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::Click(c) => Some((c.item, c.position)),
            CanvasEvent::DragBegin(_) => panic!("2 px is under the threshold"),
            _ => None,
        })
        .collect();
    assert_eq!(clicks, [(Some(0), local(7., 6.))]);
    log.borrow_mut().clear();

    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    vcx.simulate_mouse_down(at(55., 5.), MouseButton::Left, shift);
    vcx.simulate_mouse_move(at(70., 5.), Some(MouseButton::Left), shift);
    // Captured: the pointer leaves the canvas and the drag goes on.
    vcx.simulate_mouse_move(
        at(300., 150.),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(at(300., 150.), MouseButton::Left, Modifiers::default());
    let drags: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::DragBegin(d) => Some((
                "begin",
                d.item,
                d.start,
                d.position,
                d.start_modifiers.shift,
                d.modifiers.shift,
            )),
            CanvasEvent::DragUpdate(d) => Some((
                "update",
                d.item,
                d.start,
                d.position,
                d.start_modifiers.shift,
                d.modifiers.shift,
            )),
            CanvasEvent::DragEnd(d) => Some((
                "end",
                d.item,
                d.start,
                d.position,
                d.start_modifiers.shift,
                d.modifiers.shift,
            )),
            CanvasEvent::Click(_) => panic!("a drag is not a click"),
            _ => None,
        })
        .collect();
    assert_eq!(
        drags,
        [
            ("begin", Some(1), local(55., 5.), local(70., 5.), true, true),
            (
                "update",
                Some(1),
                local(55., 5.),
                local(300., 150.),
                true,
                false
            ),
            (
                "end",
                Some(1),
                local(55., 5.),
                local(300., 150.),
                true,
                false
            ),
        ]
    );
}

#[guiraffe_gpui::test]
fn escape_cancels_a_drag(cx: &mut TestAppContext) {
    let (state, _, log, vcx) = mount(cx);
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(at(30., 5.), Some(MouseButton::Left), Modifiers::default());
    assert!(
        vcx.update(|w, cx| state.read(cx).focus_handle(cx).is_focused(w)),
        "a press focuses the canvas"
    );
    vcx.simulate_keystrokes("escape");
    vcx.simulate_mouse_up(at(30., 5.), MouseButton::Left, Modifiers::default());
    let kinds: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::DragBegin(_) => Some("begin"),
            CanvasEvent::DragCancel(_) => Some("cancel"),
            CanvasEvent::DragEnd(_) => Some("end"),
            CanvasEvent::Click(_) => Some("click"),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        ["begin", "cancel"],
        "no end and no click after cancel"
    );
}

#[guiraffe_gpui::test]
fn the_cursor_follows_the_hovered_item_and_the_drag(cx: &mut TestAppContext) {
    let (state, _, _, vcx) = mount(cx);
    let cursor = |vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| {
            w.render_frame(cx);
            Some(state.read(cx).cursor())
        })
    };
    vcx.simulate_mouse_move(at(150., 80.), None, Modifiers::default());
    assert_eq!(cursor(vcx), Some(CursorStyle::Arrow));
    vcx.simulate_mouse_move(at(5., 5.), None, Modifiers::default());
    assert_eq!(cursor(vcx), Some(CursorStyle::PointingHand));
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(at(30., 5.), Some(MouseButton::Left), Modifiers::default());
    assert_eq!(cursor(vcx), Some(CursorStyle::ClosedHand));
    vcx.simulate_mouse_up(at(150., 80.), MouseButton::Left, Modifiers::default());
    assert_eq!(cursor(vcx), Some(CursorStyle::Arrow));
}

// --- One undo step per drag ---------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Note {
    x: f32,
}

#[derive(Debug)]
struct MoveTo(f32);
impl Event<Note> for MoveTo {
    fn handle(self, fx: &mut Fx<'_, Note>) {
        fx.update(|n| n.x = self.0);
    }
}

#[guiraffe_gpui::test]
fn a_drag_is_one_undo_step(cx: &mut TestAppContext) {
    let (state, _, _, vcx) = mount(cx);
    let store = vcx.update(|_, cx| {
        let store = Store::new(Note { x: 0. }, cx);
        store.enable_undo(50, cx);
        store
    });
    let s = store.clone();
    vcx.update(|_, cx| {
        cx.subscribe(&state, move |_, e: &CanvasEvent<u32>, cx| match e {
            CanvasEvent::DragBegin(_) => s.begin_undo_group(cx),
            CanvasEvent::DragUpdate(d) => s.dispatch_now(MoveTo(f32::from(d.delta().x)), cx),
            CanvasEvent::DragEnd(d) => {
                s.dispatch_now(MoveTo(f32::from(d.delta().x)), cx);
                s.end_undo_group(cx);
            }
            _ => {}
        })
        .detach()
    });
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    for x in [20., 40., 60., 80.] {
        vcx.simulate_mouse_move(at(x, 5.), Some(MouseButton::Left), Modifiers::default());
    }
    vcx.simulate_mouse_up(at(100., 5.), MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| store.state(cx).x), 95.);
    vcx.update(|_, cx| store.dispatch_now(guiraffe_state::UndoEvent, cx));
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| store.state(cx).x),
        0.,
        "one undo reverts the whole drag"
    );
    assert!(!vcx.update(|_, cx| store.can_undo(cx)));
}

// --- Virtual items ------------------------------------------------------------

fn cells(n: u64) -> Vec<VirtualItem> {
    (0..n)
        .map(|k| {
            VirtualItem::new(
                k,
                Bounds::new(local(k as f32 * 50., 0.), size(px(40.), px(40.))),
                Role::Button,
                format!("Step {}", k + 1),
            )
            .checked(k % 2 == 0)
            .capabilities(Capabilities::ACTIVATE)
        })
        .collect()
}

#[guiraffe_gpui::test]
fn items_register_on_the_bus_reach_the_host_and_unregister(cx: &mut TestAppContext) {
    let (state, _, log, vcx) = mount(cx);
    let seen: Rc<RefCell<Vec<(u64, String, Source)>>> = Rc::default();
    let s = seen.clone();
    vcx.update(|_, cx| {
        state.update(cx, |c, cx| {
            c.register("drums/grid");
            c.on_item_action(move |key, action: &Action, source, _, _| {
                s.borrow_mut().push((key, action.name.to_string(), source));
                Ok(Outcome::EMPTY)
            });
            c.set_items(cells(3), cx);
        })
    });
    vcx.update(|w, cx| w.render_frame(cx));
    vcx.run_until_parked();
    let id = |vcx: &mut VisualTestContext, k| vcx.update(|_, cx| state.read(cx).item_id(k));
    let two = id(vcx, 2).unwrap_or_else(|| panic!("registered"));
    let kinds = vcx.update(|w, cx| {
        ActionBus::controls_in(w, cx)
            .filter(|control| control.kind == "canvas-item")
            .count()
    });
    assert_eq!(kinds, 3);
    let snap = vcx
        .update(|w, cx| ActionBus::query_in(two, w, cx))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        (snap.label.as_deref(), snap.checked),
        (Some("Step 3"), Some(true))
    );
    let activate = Action {
        name: names::ACTIVATE.into(),
        payload: Value::Null,
    };
    vcx.update(|w, cx| ActionBus::dispatch_in(two, &activate, Source::Mcp, w, cx))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(*seen.borrow(), [(2, "activate".to_string(), Source::Mcp)]);
    // Focus over the bus moves keyboard focus to the item.
    let focus = Action {
        name: names::FOCUS.into(),
        payload: Value::Null,
    };
    vcx.update(|w, cx| ActionBus::dispatch_in(two, &focus, Source::Script, w, cx))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(vcx.update(|_, cx| state.read(cx).focused_item()), Some(2));
    assert!(log.borrow().iter().any(|e| matches!(
        e,
        CanvasEvent::FocusItem {
            key: Some(2),
            source: Source::Script
        }
    )));
    // Removing an item unregisters it; the others keep their ids.
    let zero = id(vcx, 0);
    vcx.update(|_, cx| state.update(cx, |c, cx| c.set_items(cells(2), cx)));
    vcx.update(|w, cx| w.render_frame(cx));
    vcx.run_until_parked();
    assert_eq!(id(vcx, 0), zero, "diffed by key");
    assert_eq!(
        vcx.update(|w, cx| ActionBus::query_in(two, w, cx)),
        Err(ActionError::UnknownTarget)
    );
    assert_eq!(
        vcx.update(|_, cx| state.read(cx).focused_item()),
        None,
        "focus left the removed item"
    );
}

#[guiraffe_gpui::test]
fn arrow_keys_move_focus_between_items_in_host_order(cx: &mut TestAppContext) {
    let (state, _, _, vcx) = mount(cx);
    let activated: Rc<RefCell<Vec<(u64, Source)>>> = Rc::default();
    let a = activated.clone();
    vcx.update(|_, cx| {
        state.update(cx, |c, cx| {
            c.register("drums/grid");
            c.on_item_action(move |key, _, source, _, _| {
                a.borrow_mut().push((key, source));
                Ok(Outcome::EMPTY)
            });
            // Host order differs from key order.
            let mut items = cells(3);
            items.swap(0, 2);
            c.set_items(items, cx);
        })
    });
    vcx.update(|w, cx| {
        w.render_frame(cx);
        state.read(cx).focus_handle(cx).focus(w, cx);
    });
    vcx.run_until_parked();
    let focused = |vcx: &mut VisualTestContext| vcx.update(|_, cx| state.read(cx).focused_item());
    vcx.simulate_keystrokes("right");
    assert_eq!(focused(vcx), Some(2), "the first in host order");
    vcx.simulate_keystrokes("right");
    assert_eq!(focused(vcx), Some(1));
    vcx.simulate_keystrokes("end");
    assert_eq!(focused(vcx), Some(0));
    vcx.simulate_keystrokes("left");
    assert_eq!(focused(vcx), Some(1));
    vcx.simulate_keystrokes("enter");
    assert_eq!(*activated.borrow(), [(1, Source::Keyboard)]);
}

#[guiraffe_gpui::test]
fn items_are_accessibility_nodes_with_roles_and_labels(cx: &mut TestAppContext) {
    let (state, _, _, vcx) = mount(cx);
    vcx.update(|_, cx| state.update(cx, |c, cx| c.set_items(cells(3), cx)));
    vcx.update(|w, cx| {
        w.render_frame(cx);
        let node = w.find(canvas_item_id(1));
        assert_eq!(node.role(), Some(Role::Button));
        assert_eq!(node.label(), Some("Step 2"));
        let b = node.bounds();
        assert_eq!((f32::from(b.origin.x), f32::from(b.size.width)), (60., 40.));
        assert_eq!(w.find_by_label("Step 3").role(), Some(Role::Button));
    });
}

#[guiraffe_gpui::test]
fn ten_thousand_items_register_and_page(cx: &mut TestAppContext) {
    let (state, _, _, vcx) = mount(cx);
    let items: Vec<VirtualItem> = (0..10_000u64)
        .map(|k| {
            VirtualItem::new(
                k,
                Bounds::new(
                    local((k % 100) as f32 * 2., (k / 100) as f32),
                    size(px(2.), px(1.)),
                ),
                Role::Button,
                format!("Cell {k}"),
            )
        })
        .collect();
    vcx.update(|_, cx| {
        state.update(cx, |c, cx| {
            c.register("big/grid");
            c.set_items(items.clone(), cx);
        })
    });
    let start = Instant::now();
    vcx.update(|w, cx| w.render_frame(cx));
    let first = start.elapsed();
    let count = vcx.update(|w, cx| {
        ActionBus::controls_in(w, cx)
            .filter(|control| control.kind == "canvas-item")
            .count()
    });
    assert_eq!(count, 10_000);
    // An unchanged set registers nothing new.
    vcx.update(|_, cx| state.update(cx, |c, cx| c.set_items(items, cx)));
    let start = Instant::now();
    vcx.update(|w, cx| w.render_frame(cx));
    let again = start.elapsed();
    eprintln!(
        "canvas: 10k items, first frame with registration {first:?}, unchanged frame {again:?}"
    );
    let page = vcx.update(|_, cx| state.read(cx).snapshot_page(9_990, 50));
    assert_eq!(page.len(), 10);
    assert_eq!(page[0].0, 9_990);
    assert_eq!(page[0].1.label.as_deref(), Some("Cell 9990"));
}

// --- Keyboard editing of focused items (#250) -----------------------------------

use guiraffe_components::canvas::{Direction, ItemKeyOutcome, ItemNavigation};

/// A focusable neighbour, a canvas of three cells, then another neighbour.
struct Row {
    before: guiraffe_gpui::FocusHandle,
    state: Entity<CanvasState<u32>>,
    after: guiraffe_gpui::FocusHandle,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use guiraffe_gpui::InteractiveElement;
        div()
            .flex()
            .child(
                div()
                    .id("before")
                    .track_focus(&self.before)
                    .w(px(20.))
                    .h(px(20.)),
            )
            .child(
                Canvas::new("row", &self.state, cx)
                    .hit_test(cell_at)
                    .w(px(200.))
                    .h(px(100.)),
            )
            .child(
                div()
                    .id("after")
                    .track_focus(&self.after)
                    .w(px(20.))
                    .h(px(20.)),
            )
    }
}

type Keys = Rc<RefCell<Vec<(u64, String, bool, bool)>>>;

/// Mount a row in `mode`; the host handles `handled` keys and records every key it hears.
fn mount_row<'a>(
    cx: &'a mut TestAppContext,
    mode: ItemNavigation,
    handled: &'static [&'static str],
) -> (Entity<Row>, Keys, &'a mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let keys: Keys = Rc::default();
    let k = keys.clone();
    let (row, vcx) = cx.add_window_view(|_, cx| {
        let state = CanvasState::<u32>::new(cx);
        state.update(cx, |c, cx| {
            c.set_items(cells(3), cx);
            c.set_item_navigation(mode);
            c.on_item_key(move |item, e, _, _| {
                k.borrow_mut()
                    .push((item, e.key.to_owned(), e.modifiers.shift, e.is_repeat));
                if handled.contains(&e.key) {
                    ItemKeyOutcome::Handled
                } else {
                    ItemKeyOutcome::Unhandled
                }
            });
        });
        Row {
            before: cx.focus_handle().tab_stop(true),
            state,
            after: cx.focus_handle().tab_stop(true),
        }
    });
    vcx.simulate_resize(size(px(400.), px(200.)));
    vcx.update(|w, cx| {
        w.render_frame(cx);
        let handle = row.read(cx).state.read(cx).focus_handle(cx);
        handle.focus(w, cx);
    });
    vcx.run_until_parked();
    (row, keys, vcx)
}

fn focused_item(row: &Entity<Row>, vcx: &mut VisualTestContext) -> Option<u64> {
    vcx.update(|_, cx| row.read(cx).state.read(cx).focused_item())
}

fn canvas_focused(row: &Entity<Row>, vcx: &mut VisualTestContext) -> bool {
    vcx.update(|w, cx| row.read(cx).state.read(cx).focus_handle(cx).is_focused(w))
}

#[guiraffe_gpui::test]
fn tab_mode_moves_between_items_leaves_at_the_ends_and_gives_arrows_to_the_host(
    cx: &mut TestAppContext,
) {
    let (row, keys, vcx) = mount_row(cx, ItemNavigation::Tab, &["left", "right", "delete"]);
    vcx.simulate_keystrokes("tab");
    assert_eq!(focused_item(&row, vcx), Some(0));
    vcx.simulate_keystrokes("tab");
    assert_eq!(focused_item(&row, vcx), Some(1));
    vcx.simulate_keystrokes("shift-right delete");
    assert_eq!(focused_item(&row, vcx), Some(1), "arrows are the host's");
    assert_eq!(
        *keys.borrow(),
        [
            (0, "tab".to_owned(), false, false),
            (1, "right".to_owned(), true, false),
            (1, "delete".to_owned(), false, false),
        ],
        "the host hears keys first, with modifiers"
    );
    vcx.simulate_keystrokes("tab tab");
    assert!(!canvas_focused(&row, vcx), "Tab past the last item leaves");
    assert!(vcx.update(|w, cx| row.read(cx).after.is_focused(w)));
    // Back in: the last focused item is restored.
    vcx.update(|w, cx| {
        let handle = row.read(cx).state.read(cx).focus_handle(cx);
        handle.focus(w, cx);
    });
    assert_eq!(focused_item(&row, vcx), Some(2), "re-entry keeps the item");
    vcx.simulate_keystrokes("shift-tab shift-tab");
    assert_eq!(focused_item(&row, vcx), Some(0));
    vcx.simulate_keystrokes("shift-tab");
    assert!(vcx.update(|w, cx| row.read(cx).before.is_focused(w)));
}

#[guiraffe_gpui::test]
fn arrows_mode_navigates_unless_the_host_handles_the_key(cx: &mut TestAppContext) {
    let (row, keys, vcx) = mount_row(cx, ItemNavigation::Arrows, &["delete", "shift-left"]);
    vcx.simulate_keystrokes("right right");
    assert_eq!(
        focused_item(&row, vcx),
        Some(1),
        "unhandled arrows navigate"
    );
    vcx.simulate_keystrokes("delete");
    assert_eq!(focused_item(&row, vcx), Some(1));
    assert!(
        keys.borrow()
            .iter()
            .any(|(k, key, _, _)| *k == 1 && key == "delete")
    );
    vcx.simulate_keystrokes("home");
    assert_eq!(focused_item(&row, vcx), Some(0));
    vcx.simulate_keystrokes("end");
    assert_eq!(focused_item(&row, vcx), Some(2));
}

#[guiraffe_gpui::test]
fn along_mode_moves_along_the_axis_and_repeats_reach_the_host(cx: &mut TestAppContext) {
    let (row, keys, vcx) = mount_row(
        cx,
        ItemNavigation::Along(guiraffe_components::Orientation::Horizontal),
        &["up", "down"],
    );
    vcx.simulate_keystrokes("right right left");
    assert_eq!(focused_item(&row, vcx), Some(0));
    vcx.simulate_keystrokes("up");
    let held = guiraffe_gpui::Keystroke::parse("up").unwrap_or_else(|_| panic!("a key"));
    for _ in 0..3 {
        let held = held.clone();
        vcx.update(move |w, cx| {
            w.dispatch_event(
                guiraffe_gpui::PlatformInput::KeyDown(guiraffe_gpui::KeyDownEvent {
                    keystroke: held,
                    is_held: true,
                    prefer_character_input: false,
                }),
                cx,
            );
        });
    }
    let ups: Vec<bool> = keys
        .borrow()
        .iter()
        .filter(|(_, k, _, _)| k == "up")
        .map(|(_, _, _, repeat)| *repeat)
        .collect();
    assert_eq!(
        ups,
        [false, true, true, true],
        "one call per press and per repeat"
    );
    assert_eq!(
        focused_item(&row, vcx),
        Some(0),
        "across the axis stays put"
    );
}

#[guiraffe_gpui::test]
fn an_arrow_target_replaces_host_order(cx: &mut TestAppContext) {
    let (row, _, vcx) = mount_row(cx, ItemNavigation::Arrows, &[]);
    vcx.update(|_, cx| {
        let state = row.read(cx).state.clone();
        state.update(cx, |c, _| {
            c.set_arrow_target(|_, d, _| (d == Direction::Right).then_some(2))
        });
    });
    vcx.simulate_keystrokes("right");
    assert_eq!(focused_item(&row, vcx), Some(2));
    vcx.simulate_keystrokes("left");
    assert_eq!(focused_item(&row, vcx), Some(2), "no target keeps focus");
}

#[guiraffe_gpui::test]
fn a_spatial_index_serves_arrow_navigation(cx: &mut TestAppContext) {
    use guiraffe_geometry::{WorldPoint, WorldRect, spatial::RectIndex};
    // Items 0, 1, 2 on a row; host order would be 0, 1, 2, but the index puts 2 left of 0.
    let (row, _, vcx) = mount_row(cx, ItemNavigation::Arrows, &[]);
    let mut index = RectIndex::new((50.0, 50.0));
    for (key, x) in [(0u64, 100.0), (1, 200.0), (2, 0.0)] {
        index.set(key, WorldRect::new(WorldPoint::new(x, 0.0), (40.0, 20.0)));
    }
    let index = Rc::new(RefCell::new(index));
    vcx.update(|_, cx| {
        let state = row.read(cx).state.clone();
        state.update(cx, |c, _| c.set_arrow_target_index(index.clone()));
    });
    vcx.simulate_keystrokes("right");
    assert_eq!(
        focused_item(&row, vcx),
        Some(2),
        "nothing focused: the leftmost"
    );
    vcx.simulate_keystrokes("right");
    assert_eq!(focused_item(&row, vcx), Some(0));
    vcx.simulate_keystrokes("right");
    assert_eq!(focused_item(&row, vcx), Some(1));
    vcx.simulate_keystrokes("right");
    assert_eq!(focused_item(&row, vcx), Some(1), "nothing further right");
    vcx.simulate_keystrokes("left left");
    assert_eq!(focused_item(&row, vcx), Some(2));
}

#[guiraffe_gpui::test]
fn a_keyboard_indicator_rings_only_after_keyboard_input(cx: &mut TestAppContext) {
    let (row, _, vcx) = mount_row(cx, ItemNavigation::Tab, &[]);
    let ring = |vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| row.read(cx).state.read(cx).focus_ring_visible(w))
    };
    // The default rings whenever an item is focused.
    vcx.simulate_keystrokes("tab");
    assert!(ring(vcx));
    vcx.update(|_, cx| {
        let state = row.read(cx).state.clone();
        state.update(cx, |s, _| {
            s.set_focus_indicator(guiraffe_core::FocusIndicator::Keyboard)
        })
    });
    assert!(ring(vcx), "keyboard focus rings");
    // A press (on the canvas at window x 20..220) moves the modality to the pointer.
    vcx.simulate_mouse_down(
        point(px(25.), px(5.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(25.), px(5.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(!ring(vcx), "no ring after a pointer press");
    vcx.simulate_keystrokes("tab");
    assert!(ring(vcx), "a key brings it back");
    vcx.update(|_, cx| {
        let state = row.read(cx).state.clone();
        state.update(cx, |s, _| {
            s.set_focus_indicator(guiraffe_core::FocusIndicator::Never)
        })
    });
    assert!(!ring(vcx));
}

#[guiraffe_gpui::test]
fn a_press_is_an_event_on_its_own_frame(cx: &mut TestAppContext) {
    let (_, _, log, vcx) = mount(cx);
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    let presses: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::Press(p) => Some((p.item, p.position)),
            _ => None,
        })
        .collect();
    assert_eq!(presses, [(Some(0), local(5., 5.))]);
    vcx.simulate_mouse_up(at(5., 5.), MouseButton::Left, Modifiers::default());
}

#[guiraffe_gpui::test]
fn jump_keys_off_leaves_home_and_end_to_the_host(cx: &mut TestAppContext) {
    let (row, keys, vcx) = mount_row(cx, ItemNavigation::Tab, &[]);
    vcx.simulate_keystrokes("tab tab");
    assert_eq!(focused_item(&row, vcx), Some(1));
    vcx.update(|_, cx| {
        let state = row.read(cx).state.clone();
        state.update(cx, |s, _| s.set_jump_keys(false));
    });
    vcx.simulate_keystrokes("home end");
    assert_eq!(focused_item(&row, vcx), Some(1), "focus stays");
    let heard: Vec<_> = keys.borrow().iter().map(|k| k.1.clone()).collect();
    assert!(
        heard.ends_with(&["home".to_owned(), "end".to_owned()]),
        "the item handler still hears them: {heard:?}"
    );
}

#[guiraffe_gpui::test]
fn escape_before_the_threshold_ends_the_press_with_a_press_cancel(cx: &mut TestAppContext) {
    let (_, _, log, vcx) = mount(cx);
    vcx.simulate_mouse_down(at(5., 5.), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(at(6., 5.), Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_keystrokes("escape");
    vcx.simulate_mouse_up(at(6., 5.), MouseButton::Left, Modifiers::default());
    let ends: Vec<&'static str> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CanvasEvent::Press(_) => Some("press"),
            CanvasEvent::PressCancel(p) => {
                assert_eq!(p.item, Some(0));
                Some("press-cancel")
            }
            CanvasEvent::Click(_) => Some("click"),
            CanvasEvent::DragBegin(_) | CanvasEvent::DragCancel(_) | CanvasEvent::DragEnd(_) => {
                Some("drag")
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        ends,
        ["press", "press-cancel"],
        "exactly one terminal event"
    );
}
