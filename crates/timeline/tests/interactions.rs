//! Real native gestures and shell invalidation, on either GPUI backend.
use guiraffe_geometry::axis::{Axis, TimeFormat};
use guiraffe_gpui::test::TestWindowExt;
use guiraffe_gpui::{
    App, AppContext, Context, Entity, Focusable, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Role, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};
use guiraffe_timeline::*;
use std::{cell::Cell, rc::Rc};
struct Shell<V: 'static> {
    view: Entity<V>,
    renders: Rc<Cell<usize>>,
}
impl<V: Render> Render for Shell<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().size_full().child(
            self.view
                .clone()
                .cached(guiraffe_gpui::StyleRefinement::default().size_full()),
        )
    }
}
struct WindowRoot<V: 'static> {
    shell: Entity<Shell<V>>,
}
impl<V: Render> Render for WindowRoot<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            self.shell
                .clone()
                .cached(guiraffe_gpui::StyleRefinement::default().size_full()),
        )
    }
}
fn mount<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut App) -> Entity<V>,
) -> (Entity<V>, Rc<Cell<usize>>, &mut VisualTestContext) {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        guiraffe_core::apply(Default::default(), cx);
    });
    let mut editor = None;
    let renders = Rc::new(Cell::new(0));
    let count = renders.clone();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let view = build(cx);
        editor = Some(view.clone());
        let shell = cx.new(|_| Shell {
            view,
            renders: count,
        });
        WindowRoot { shell }
    });
    vcx.run_until_parked();
    (editor.expect("editor"), renders, vcx)
}
fn click(vcx: &mut VisualTestContext, p: guiraffe_gpui::Point<guiraffe_gpui::Pixels>, shift: bool) {
    vcx.simulate_click(
        p,
        Modifiers {
            shift,
            ..Default::default()
        },
    );
    vcx.run_until_parked();
}
fn drag(
    vcx: &mut VisualTestContext,
    a: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    b: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
) {
    vcx.simulate_mouse_down(a, MouseButton::Left, Default::default());
    vcx.simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(b, MouseButton::Left, Default::default());
    vcx.run_until_parked();
}
#[guiraffe_gpui::test]
fn ruler_drags_commit_one_undo_step(cx: &mut TestAppContext) {
    use guiraffe_state::UndoEvent;
    use guiraffe_timeline::ruler_model::*;
    let store = cx.update(|cx| ruler_store(RulerModel::new(0.0..16., TimeFormat::Seconds), 8, cx));
    let (ruler, _, vcx) = mount(cx, |cx| {
        TimeRuler::new(store.clone(), Axis::new(0., 16., 800.), cx)
    });
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let _sub = vcx.update(|window, cx| {
        TimeRuler::register(&ruler, "test.ruler", window, cx);
        cx.subscribe(&ruler, move |_, event: &RulerEvent, _| {
            assert_eq!(event.source, guiraffe_core::protocol::Source::Pointer);
            observed.set(observed.get() + 1);
        })
    });
    let b = vcx.debug_bounds("time-ruler").expect("mounted ruler");
    let p = |x| point(b.origin.x + px(x), b.origin.y + px(12.));
    drag(vcx, p(50.), p(200.));
    vcx.update(|_, cx| {
        assert_eq!(store.state(cx).loop_range, Some(1.0..4.0));
        store.dispatch_now(UndoEvent, cx);
        assert!(store.state(cx).loop_range.is_none());
        assert!(!store.can_undo(cx));
        store.dispatch_now(SetRuler(RulerAction::SetRange { range: 1.0..4.0 }), cx);
        store.dispatch_now(
            SetRuler(RulerAction::AddLocator {
                id: LocatorId(9),
                name: "A".into(),
                time: 6.,
            }),
            cx,
        );
    });
    assert_eq!(count.get(), 1);
    drag(vcx, p(200.), p(250.));
    vcx.update(|_, cx| {
        assert_eq!(store.state(cx).loop_range, Some(1.0..5.0));
        store.dispatch_now(UndoEvent, cx);
        assert_eq!(store.state(cx).loop_range, Some(1.0..4.0));
        assert!(!store.can_undo(cx));
    });
    drag(vcx, p(300.), p(350.));
    vcx.update(|_, cx| {
        assert_eq!(store.state(cx).locators[&LocatorId(9)].time, 7.);
        store.dispatch_now(UndoEvent, cx);
        assert_eq!(store.state(cx).locators[&LocatorId(9)].time, 6.);
        assert!(!store.can_undo(cx));
    });
    assert_eq!(count.get(), 3);
    drop(_sub);
    vcx.update(|window, cx| {
        use guiraffe_core::protocol::{Action, ActionBus, ControlId, Source};
        let id = ControlId::lookup("test.ruler/locators/9", cx).expect("locator target");
        assert_eq!(
            ActionBus::query_in(id, window, cx)
                .expect("registered locator snapshot")
                .label
                .as_deref(),
            Some("A")
        );
        ActionBus::dispatch_in(
            id,
            &Action {
                name: "set_value".into(),
                payload: 8.0.into(),
            },
            Source::Mcp,
            window,
            cx,
        )
        .expect("locator accepts a finite time");
        assert_eq!(store.state(cx).locators[&LocatorId(9)].time, 8.);
        assert!(ControlId::lookup("test.ruler/range", cx).is_some());
    });
}

#[guiraffe_gpui::test]
fn host_owned_ruler_history_replays_event_undo_and_redo(cx: &mut TestAppContext) {
    use guiraffe_timeline::ruler_model::*;
    let store = cx.update(|cx| {
        ruler_store(
            RulerModel::new(0.0..16., TimeFormat::Seconds),
            RulerHistory::Host,
            cx,
        )
    });
    let (ruler, _, vcx) = mount(cx, |cx| {
        TimeRuler::new(store.clone(), Axis::new(0., 16., 800.), cx)
    });
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = events.clone();
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&ruler, move |_, event: &RulerEvent, _| {
            log.borrow_mut().push(event.clone())
        })
    });
    let b = vcx.debug_bounds("time-ruler").expect("mounted ruler");
    let p = |x| point(b.origin.x + px(x), b.origin.y + px(12.));
    drag(vcx, p(50.), p(200.));
    let event = events.borrow().last().cloned().expect("a drag event");
    assert_eq!(event.undo, vec![RulerAction::ClearRange]);
    assert_eq!(event.redo, vec![RulerAction::SetRange { range: 1.0..4.0 }]);
    vcx.update(|_, cx| {
        assert!(!store.can_undo(cx), "the host owns the history");
        for a in event.undo.clone() {
            store.dispatch_now(SetRuler(a), cx);
        }
        assert_eq!(store.state(cx).loop_range, None);
        for a in event.redo.clone() {
            store.dispatch_now(SetRuler(a), cx);
        }
        assert_eq!(store.state(cx).loop_range, Some(1.0..4.0));
        assert_eq!(ruler.read(cx).store().state(cx).loop_range, Some(1.0..4.0));
    });
    assert_eq!(events.borrow().len(), 1, "host replays are silent");
    // A click seeks: an event with nothing to undo.
    click(vcx, p(400.), false);
    let seek = events.borrow().last().cloned().expect("a seek event");
    assert_eq!(seek.change, RulerChange::Seek(8.));
    assert!(seek.undo.is_empty() && seek.redo.is_empty());
    // Bounds follow the song silently and clamp the loop.
    vcx.update(|_, cx| {
        ruler.update(cx, |r, cx| r.set_bounds(0.0..3.0, cx));
        assert_eq!(store.state(cx).bounds, 0.0..3.0);
        assert_eq!(store.state(cx).loop_range, Some(1.0..3.0));
        assert_eq!(store.state(cx).playhead(), 3.0);
    });
    assert_eq!(events.borrow().len(), 2);
}

#[guiraffe_gpui::test]
fn ruler_loop_toggle_flips_the_loop_from_the_pointer(cx: &mut TestAppContext) {
    use guiraffe_timeline::ruler_model::*;
    let store = cx.update(|cx| ruler_store(RulerModel::new(0.0..16., TimeFormat::Seconds), 8, cx));
    let (ruler, _, vcx) = mount(cx, |cx| {
        TimeRuler::new(store.clone(), Axis::new(0., 16., 800.), cx)
    });
    assert!(
        vcx.debug_bounds("ruler-loop-toggle").is_none(),
        "off by default"
    );
    let sources = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = sources.clone();
    let _sub = vcx.update(|_, cx| {
        ruler.update(cx, |r, cx| r.set_loop_toggle(true, cx));
        cx.subscribe(&ruler, move |_, event: &RulerEvent, _| {
            log.borrow_mut().push((event.change.clone(), event.source))
        })
    });
    vcx.run_until_parked();
    let toggle = vcx
        .debug_bounds("ruler-loop-toggle")
        .expect("the toggle is shown");
    click(vcx, toggle.center(), false);
    vcx.update(|_, cx| assert!(store.state(cx).loop_enabled));
    click(vcx, toggle.center(), false);
    vcx.update(|_, cx| {
        assert!(!store.state(cx).loop_enabled);
        assert_eq!(store.state(cx).playhead(), 0.0, "the toggle does not seek");
    });
    assert_eq!(
        *sources.borrow(),
        [
            (
                RulerChange::Enabled(true),
                guiraffe_core::protocol::Source::Pointer
            ),
            (
                RulerChange::Enabled(false),
                guiraffe_core::protocol::Source::Pointer
            ),
        ]
    );
}

#[guiraffe_gpui::test]
fn ruler_locators_report_context_menus_double_clicks_and_hover(cx: &mut TestAppContext) {
    use guiraffe_timeline::ruler_model::*;
    let store = cx.update(|cx| {
        let mut model = RulerModel::new(0.0..16., TimeFormat::Seconds);
        model.apply(RulerAction::AddLocator {
            id: LocatorId(4),
            name: "Chorus".into(),
            time: 8.,
        });
        model.apply(RulerAction::RecolorLocator {
            id: LocatorId(4),
            color: Some(guiraffe_core::ColorName::Grape),
        });
        ruler_store(model, 8, cx)
    });
    let (ruler, _, vcx) = mount(cx, |cx| {
        TimeRuler::new(store.clone(), Axis::new(0., 16., 800.), cx)
    });
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = events.clone();
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&ruler, move |_, event: &LocatorEvent, _| {
            log.borrow_mut().push((event.id, event.gesture))
        })
    });
    let b = vcx.debug_bounds("time-ruler").expect("mounted ruler");
    let p = |x| point(b.origin.x + px(x), b.origin.y + px(12.));
    vcx.simulate_mouse_move(p(100.), None, Default::default());
    vcx.update(|_, cx| assert_eq!(ruler.read(cx).hovered_locator(), None));
    vcx.simulate_mouse_move(p(398.), None, Default::default());
    vcx.update(|_, cx| assert_eq!(ruler.read(cx).hovered_locator(), Some(LocatorId(4))));
    vcx.simulate_mouse_down(p(398.), MouseButton::Right, Default::default());
    vcx.simulate_mouse_up(p(398.), MouseButton::Right, Default::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(ruler.read(cx).active_locator(), Some(LocatorId(4)));
        ruler.update(cx, |r, cx| r.set_active_locator(None, cx));
    });
    // The label's own area reports the same gestures.
    let label = vcx
        .debug_bounds("ruler-locator-4")
        .expect("the locator label");
    let on_label = point(label.origin.x + px(20.), label.center().y);
    vcx.simulate_mouse_move(on_label, None, Default::default());
    vcx.update(|_, cx| assert_eq!(ruler.read(cx).hovered_locator(), Some(LocatorId(4))));
    vcx.simulate_click(on_label, Default::default());
    vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: on_label,
        modifiers: Default::default(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_mouse_up(on_label, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [
            (LocatorId(4), LocatorGesture::ContextMenu),
            (LocatorId(4), LocatorGesture::DoubleClick),
        ]
    );
    vcx.update(|_, cx| {
        assert_eq!(ruler.read(cx).active_locator(), Some(LocatorId(4)));
        assert_eq!(store.state(cx).locators[&LocatorId(4)].time, 8., "no drag");
    });
}

fn dope(cx: &mut App) -> Entity<DopeSheet> {
    DopeSheet::new(
        vec![Channel::group(
            "Object",
            vec![
                Channel::new("x", vec![0.5, 1.]),
                Channel::new("y", vec![0.7, 1.3]),
            ],
        )],
        TimeFormat::Frames(10.),
        3.,
        cx,
    )
}
fn dope_at(
    v: &Entity<DopeSheet>,
    vcx: &mut VisualTestContext,
    row: usize,
    time: f64,
) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
    let b = vcx.debug_bounds("dope-body").expect("body");
    let x = vcx.update(|_, cx| v.read(cx).axis().x(time));
    point(
        b.left() + px(x as f32),
        b.top() + px(row as f32 * guiraffe_timeline::dope_sheet::ROW_H + 14.),
    )
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dope_pointer_multiselect_moves_together_and_keeps_shell(cx: &mut TestAppContext) {
    let (view, _renders, vcx) = mount(cx, dope);
    let a = dope_at(&view, vcx, 1, 0.5);
    click(vcx, a, false);
    let b = dope_at(&view, vcx, 2, 0.7);
    click(vcx, b, true);
    assert_eq!(vcx.update(|_, cx| view.read(cx).model().selected.len()), 2);
    let target = dope_at(&view, vcx, 1, 1.5);
    drag(vcx, a, target);
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys().to_vec()),
        vec![1., 1.5]
    );
    let y = vcx.update(|_, cx| view.read(cx).channels()[2].keys().to_vec());
    assert!((y[1] - 1.7).abs() < 1e-10);
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dope_box_selection_channel_controls_and_global_lock(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, dope);
    let a = dope_at(&view, vcx, 1, 0.2);
    let b = dope_at(&view, vcx, 2, 1.2);
    drag(vcx, a, b);
    assert_eq!(vcx.update(|_, cx| view.read(cx).model().selected.len()), 3);
    for (selector, kind) in [
        ("channel-mute-1", 0),
        ("channel-lock-1", 1),
        ("channel-visible-1", 2),
    ] {
        let p = vcx.debug_bounds(selector).expect(selector).center();
        click(vcx, p, false);
        assert!(vcx.update(|_, cx| {
            let c = &view.read(cx).channels()[1];
            match kind {
                0 => c.muted,
                1 => c.locked,
                _ => !c.visible,
            }
        }));
    }
    let collapse = vcx
        .debug_bounds("channel-expand-0")
        .expect("expand")
        .center();
    click(vcx, collapse, false);
    assert_eq!(vcx.update(|_, cx| view.read(cx).model().rows().len()), 1);
    click(vcx, collapse, false);
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_editable(false, cx)));
    vcx.run_until_parked();
    let before = vcx.update(|_, cx| view.read(cx).channels().to_vec());
    let a = dope_at(&view, vcx, 2, 0.7);
    let b = dope_at(&view, vcx, 2, 1.8);
    drag(vcx, a, b);
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels().to_vec()),
        before
    );
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dope_keyboard_is_opt_in_and_per_channel_locks_survive(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, dope);
    let a = dope_at(&view, vcx, 1, 0.5);
    click(vcx, a, false);
    vcx.simulate_keystrokes("delete");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys().len()),
        2
    );
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_focusable(true, cx)));
    vcx.run_until_parked();
    click(vcx, a, false);
    assert!(
        !vcx.update(|w, cx| view.read(cx).focus_handle(cx).is_focused(w)),
        "pointer must not take focus even when opted in"
    );
    vcx.update(|w, cx| {
        let focus = view.read(cx).focus_handle(cx);
        w.focus(&focus, cx);
    });
    vcx.simulate_keystrokes("right");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys()[0]),
        0.6
    );
    vcx.simulate_keystrokes("ctrl-d");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys().len()),
        3
    );
    vcx.simulate_keystrokes("delete");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys().len()),
        2
    );
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_locked(1, true, cx)));
    vcx.simulate_keystrokes("ctrl-a delete");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).channels()[1].keys().len()),
        2
    );
    assert!(vcx.update(|_, cx| view.read(cx).channels()[2].keys().is_empty()));
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn bar_sparse_pointer_path_draws_every_bar_and_lock_blocks(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, |cx| BarCurveView::new(BarCurve::new(32, 0., 1.), cx));
    let before = vcx.debug_bounds("bar-curve").expect("bars");
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_value_labels(false, cx)));
    vcx.run_until_parked();
    let b = vcx.debug_bounds("bar-curve").expect("bars");
    assert_eq!(b, before);
    let a = point(b.left() + b.size.width / 64., b.bottom() - px(1.));
    let end = point(b.right() - b.size.width / 64., b.top() + px(1.));
    drag(vcx, a, end);
    let values = vcx.update(|_, cx| view.read(cx).model().values().to_vec());
    assert_eq!(values.len(), 32);
    assert!(
        values.windows(2).all(|v| v[1] > v[0]),
        "no gaps between sparse events"
    );
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_editable(false, cx)));
    vcx.run_until_parked();
    drag(vcx, end, a);
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).model().values().to_vec()),
        values
    );
}
fn curves(cx: &mut App) -> Entity<CurveView> {
    let mut c = Curve::default();
    let mut k = Key::new(0.5, 0.5, Interp::Bezier);
    k.in_handle = (-0.2, -0.2);
    k.out_handle = (0.2, 0.2);
    c.set(k);
    c.set(Key::new(1.5, 0.8, Interp::Linear));
    CurveView::new(c, 0., 2., 0., 1., cx)
}
fn curve_at(
    v: &Entity<CurveView>,
    vcx: &mut VisualTestContext,
    t: f64,
    value: f64,
) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
    let b = vcx.debug_bounds("curve-body").expect("curve");
    let (x, y) = vcx.update(|_, cx| {
        let v = v.read(cx);
        (v.axis().x(t), v.range().y(value))
    });
    point(b.left() + px(x as f32), b.top() + px(y as f32))
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn curve_key_and_tangent_pointer_edits_keep_shell(cx: &mut TestAppContext) {
    let (view, _renders, vcx) = mount(cx, curves);
    let a = curve_at(&view, vcx, 0.5, 0.5);
    click(vcx, a, false);
    assert_eq!(vcx.update(|_, cx| view.read(cx).selection()), Some((0, 0)));
    let h = curve_at(&view, vcx, 0.7, 0.7);
    let to = curve_at(&view, vcx, 0.9, 0.6);
    drag(vcx, h, to);
    let key = vcx.update(|_, cx| view.read(cx).curve().keys()[0]);
    assert!((key.out_handle.0 - 0.4).abs() < 0.02);
    let a = curve_at(&view, vcx, 0.5, 0.5);
    let b = curve_at(&view, vcx, 0.6, 0.4);
    drag(vcx, a, b);
    let key = vcx.update(|_, cx| view.read(cx).curve().keys()[0]);
    assert!((key.t - 0.6).abs() < 0.02);
    assert!((key.v - 0.4).abs() < 0.02);
}
#[guiraffe_gpui::test]
fn external_curve_api_multi_visibility_and_segment_edits(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, curves);
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.insert_at(1., cx), Some(1));
            assert!(v.select_key(0, 1, cx));
            assert!(v.set_interpolation(Interp::Constant, cx));
            v.set_tangent_mode(TangentMode::Mirrored);
            assert!(v.set_tangent(false, (0.1, 0.2), cx));
            let index = v.add_curve(
                CurveSeries::new("other", Curve::default(), guiraffe_core::ColorName::Red),
                cx,
            );
            v.set_curve_visible(index, false, cx);
            assert!(!v.curves()[index].visible);
            assert!(v.remove_selected(cx));
            v.fit_view(true, cx);
        })
    });
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| view.read(cx).curve().keys().len()), 2);
}

#[guiraffe_gpui::test]
fn editing_apis_invalidate_only_the_editor(cx: &mut TestAppContext) {
    {
        let (view, renders, vcx) = mount(cx, dope);
        let before = renders.get();
        assert!(before > 0);
        vcx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.select_all(cx);
                v.nudge(2., cx);
            })
        });
        vcx.run_until_parked();
        assert_eq!(
            vcx.update(|_, cx| view.read(cx).channels()[1].keys()[0]),
            0.7
        );
        assert_eq!(renders.get(), before, "dope API keeps shell");
    }
    {
        let (view, renders, vcx) = mount(cx, curves);
        let before = renders.get();
        assert!(before > 0);
        vcx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.insert_at(1., cx);
            })
        });
        vcx.run_until_parked();
        assert_eq!(vcx.update(|_, cx| view.read(cx).curve().keys().len()), 3);
        assert_eq!(renders.get(), before, "curve API keeps shell");
    }
    {
        let (view, renders, vcx) = mount(cx, |cx| BarCurveView::new(BarCurve::new(32, 0., 1.), cx));
        let before = renders.get();
        assert!(before > 0);
        vcx.update(|_, cx| view.update(cx, |v, cx| v.draw_to(4., 0.8, cx)));
        vcx.run_until_parked();
        assert_eq!(vcx.update(|_, cx| view.read(cx).model().values()[4]), 0.8);
        assert_eq!(renders.get(), before, "bar API keeps shell");
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn gantt_and_tracks_row_lock_buttons_toggle_admission(cx: &mut TestAppContext) {
    {
        let (view, _, vcx) = mount(cx, |cx| {
            GanttView::new(
                vec![Task {
                    id: 7,
                    name: "Task".into(),
                    not_before: 0.,
                    duration: 2.,
                    after: vec![],
                }],
                TimeFormat::Seconds,
                cx,
            )
        });
        let button = vcx
            .debug_bounds("task-lock-0")
            .expect("lock button")
            .center();
        click(vcx, button, false);
        assert!(vcx.update(|_, cx| view.read(cx).is_locked(7)));
        vcx.update(|_, cx| {
            view.update(cx, |v, _| {
                let x = v.axis().x(1.);
                assert!(!v.press(0, x));
            })
        });
        click(vcx, button, false);
        assert!(!vcx.update(|_, cx| view.read(cx).is_locked(7)));
    }
    {
        let mut track = Track::default();
        let id = track.insert(0., 2.).expect("clip");
        let (view, _, vcx) = mount(cx, |cx| {
            TracksView::new(vec![("Track".into(), track)], TimeFormat::Seconds, 3., cx)
        });
        let button = vcx
            .debug_bounds("track-lock-0")
            .expect("lock button")
            .center();
        click(vcx, button, false);
        assert!(vcx.update(|_, cx| {
            view.read(cx)
                .is_locked(guiraffe_timeline::tracks_model::ClipRef::new(0, id))
        }));
        click(vcx, button, false);
        assert!(!vcx.update(|_, cx| {
            view.read(cx)
                .is_locked(guiraffe_timeline::tracks_model::ClipRef::new(0, id))
        }));
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dense_tracks_select_a_clip_by_canvas_position(cx: &mut TestAppContext) {
    for (count, target) in [(64, 27), (10_000, 4_321)] {
        let mut track = Track::default();
        for i in 0..count {
            track.insert(f64::from(i) * 2., 1.5);
        }
        let (view, _, vcx) = mount(cx, |cx| {
            TracksView::new(
                vec![("Track".into(), track)],
                TimeFormat::Seconds,
                f64::from(count) * 2.,
                cx,
            )
        });
        let body = vcx.debug_bounds("tracks-body").expect("tracks canvas");
        let x = vcx.update(|_, cx| view.read(cx).axis().x(f64::from(target) * 2. + 0.75));
        click(vcx, body.origin + point(px(x as f32), px(20.)), false);
        assert_eq!(
            vcx.update(|_, cx| view.read(cx).selected(cx)),
            Some((0, target + 1))
        );
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn gantt_virtual_rows_scroll_and_hit_test_content_coordinates(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, |cx| {
        GanttView::new(
            (0..10_000)
                .map(|id| Task {
                    id,
                    name: format!("Task {id}"),
                    not_before: 0.0,
                    duration: 2.0,
                    after: Vec::new(),
                })
                .collect(),
            TimeFormat::Seconds,
            cx,
        )
    });
    assert!(vcx.debug_bounds("task-lock-0").is_some());
    assert!(vcx.debug_bounds("task-lock-9999").is_none());
    let body = vcx.debug_bounds("gantt-body").expect("Gantt body");
    vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: body.center(),
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.0), px(-320_000.0))),
        ..Default::default()
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("task-lock-0").is_none());
    assert!(vcx.debug_bounds("task-lock-9999").is_some());
    click(vcx, point(body.center().x, body.bottom() - px(16.0)), false);
    assert_eq!(vcx.update(|_, cx| view.read(cx).selected()), Some(9999));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dope_virtual_rows_scroll_without_instantiating_offscreen_controls(cx: &mut TestAppContext) {
    let (_, _, vcx) = mount(cx, |cx| {
        DopeSheet::new(
            (0..10_000)
                .map(|i| Channel::new(format!("Channel {i}"), vec![0.5]))
                .collect(),
            TimeFormat::Frames(24.),
            1.,
            cx,
        )
    });
    assert!(vcx.debug_bounds("channel-lock-0").is_some());
    assert!(vcx.debug_bounds("channel-lock-9999").is_none());
    let p = vcx.debug_bounds("dope-body").expect("body").center();
    vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p,
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.), px(-300_000.))),
        ..Default::default()
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("channel-lock-0").is_none());
    assert!(vcx.debug_bounds("channel-lock-9999").is_some());
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn additive_box_selection_can_shrink_without_leaving_trailing_keys(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, dope);
    let b = dope_at(&view, vcx, 2, 1.3);
    click(vcx, b, false);
    let start = dope_at(&view, vcx, 1, 0.2);
    let wide = dope_at(&view, vcx, 1, 1.2);
    let narrow = dope_at(&view, vcx, 1, 0.6);
    vcx.simulate_mouse_down(
        start,
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    vcx.simulate_mouse_move(wide, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_move(narrow, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(narrow, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    let selected = vcx.update(|_, cx| view.read(cx).model().selected.clone());
    assert_eq!(selected.len(), 2);
    assert!(selected.contains(&(1, 0.5_f64.to_bits())));
    assert!(selected.contains(&(2, 1.3_f64.to_bits())));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn new_surfaces_have_roles_opt_in_focus_and_shared_ring(cx: &mut TestAppContext) {
    {
        let (view, _, vcx) = mount(cx, dope);
        let p = dope_at(&view, vcx, 1, 0.5);
        click(vcx, p, false);
        assert!(!vcx.update(|w, cx| view.read(cx).focus_handle(cx).is_focused(w)));
        vcx.update(|w, cx| {
            w.render_frame(cx);
            let node = w.find("dope-sheet");
            assert_eq!(node.role(), Some(Role::Tree));
            assert_eq!(node.label(), Some("Dope sheet"));
        });
        vcx.update(|_, cx| view.update(cx, |v, cx| v.set_focusable(true, cx)));
        let before = vcx.debug_bounds("dope-body").expect("body");
        vcx.update(|w, cx| {
            w.focus_next(cx);
            w.press("f13", cx);
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("focus-ring").is_some());
        assert_eq!(vcx.debug_bounds("dope-body"), Some(before));
    }
    {
        let (view, _, vcx) = mount(cx, curves);
        let p = curve_at(&view, vcx, 0.5, 0.5);
        click(vcx, p, false);
        assert!(!vcx.update(|w, cx| view.read(cx).focus_handle(cx).is_focused(w)));
        vcx.update(|w, cx| {
            w.render_frame(cx);
            let node = w.find("curve-body");
            assert_eq!(node.role(), Some(Role::Group));
            assert_eq!(node.label(), Some("Curve editor"));
        });
        vcx.update(|_, cx| view.update(cx, |v, cx| v.set_focusable(Some(true), cx)));
        let before = vcx.debug_bounds("curve-body").expect("body");
        vcx.update(|w, cx| {
            w.focus_next(cx);
            w.press("f13", cx);
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("focus-ring").is_some());
        assert_eq!(vcx.debug_bounds("curve-body"), Some(before));
    }
    {
        let (view, _, vcx) = mount(cx, |cx| BarCurveView::new(BarCurve::new(8, 0., 1.), cx));
        let p = vcx.debug_bounds("bar-curve").expect("bars").center();
        click(vcx, p, false);
        assert!(!vcx.update(|w, cx| view.read(cx).focus_handle(cx).is_focused(w)));
        vcx.update(|w, cx| {
            w.render_frame(cx);
            let node = w.find("bar-curve");
            assert_eq!(node.role(), Some(Role::Group));
            assert_eq!(node.label(), Some("Bar curve editor"));
        });
        vcx.update(|_, cx| view.update(cx, |v, cx| v.set_focusable(Some(true), cx)));
        let before = vcx.debug_bounds("bar-curve").expect("bars");
        vcx.update(|w, cx| {
            w.focus_next(cx);
            w.press("f13", cx);
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("focus-ring").is_some());
        assert_eq!(vcx.debug_bounds("bar-curve"), Some(before));
    }
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dope_grab_offset_does_not_jump_on_first_move(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, |cx| {
        DopeSheet::new(
            vec![Channel::new("x", vec![0.5])],
            TimeFormat::Seconds,
            2.,
            cx,
        )
    });
    let b = vcx.debug_bounds("dope-body").expect("body");
    let (x, scale) = vcx.update(|_, cx| {
        let a = view.read(cx).axis();
        (a.x(0.5), a.scale)
    });
    let press = point(b.left() + px(x as f32 + 5.), b.top() + px(14.));
    let end = point(press.x + px(1.), press.y);
    drag(vcx, press, end);
    let time = vcx.update(|_, cx| view.read(cx).channels()[0].keys()[0]);
    assert!((time - 0.5 - scale).abs() < 1e-7);
}
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn box_anchor_stays_on_original_content_row_during_scroll(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, |cx| {
        DopeSheet::new(
            (0..100)
                .map(|i| Channel::new(format!("row{i}"), vec![0.5]))
                .collect(),
            TimeFormat::Seconds,
            1.,
            cx,
        )
    });
    let a = dope_at(&view, vcx, 0, 0.1);
    let end = dope_at(&view, vcx, 1, 0.8);
    vcx.simulate_mouse_down(a, MouseButton::Left, Default::default());
    vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: a,
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.), px(-56.))),
        ..Default::default()
    });
    vcx.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    let selected = vcx.update(|_, cx| view.read(cx).model().selected.clone());
    assert_eq!(selected.len(), 4);
    assert!(selected.contains(&(0, 0.5_f64.to_bits())));
    assert!(selected.contains(&(3, 0.5_f64.to_bits())));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn curve_pointer_drag_snaps_while_dragging_and_shift_bypasses(cx: &mut TestAppContext) {
    let (view, _, vcx) = mount(cx, curves);
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_snap(
                guiraffe_geometry::snap::Snap2 {
                    x: guiraffe_geometry::snap::Snap::every(0.25),
                    y: guiraffe_geometry::snap::Snap::every(0.25),
                },
                cx,
            )
        })
    });
    let key = |vcx: &mut VisualTestContext| vcx.update(|_, cx| view.read(cx).curve().keys()[1]);
    let mid = curve_at(&view, vcx, 1.36, 0.42);
    let none = guiraffe_gpui::Modifiers::default();
    let shift = guiraffe_gpui::Modifiers::shift();
    // Pointer events carry the bypass while the view is unfocused.
    let a = curve_at(&view, vcx, 1.5, 0.8);
    let to = curve_at(&view, vcx, 1.36, 0.42);
    vcx.simulate_mouse_down(a, guiraffe_gpui::MouseButton::Left, none);
    vcx.simulate_mouse_move(to, Some(guiraffe_gpui::MouseButton::Left), shift);
    let k = key(vcx);
    assert!(
        (k.t - 1.36).abs() < 0.02 && (k.v - 0.42).abs() < 0.02,
        "shift on the move frees: {k:?}"
    );
    vcx.simulate_mouse_up(to, guiraffe_gpui::MouseButton::Left, shift);
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            let mut c = v.curve().clone();
            c.move_key(1, 1.5, 0.8);
            v.set_curve(c, cx);
            v.set_focusable(Some(true), cx);
        })
    });
    // A bypass toggled without moving needs focus (modifier events follow focus).
    vcx.update(|w, cx| view.read(cx).focus_handle(cx).focus(w, cx));
    vcx.simulate_mouse_down(a, guiraffe_gpui::MouseButton::Left, none);
    vcx.simulate_mouse_move(mid, Some(guiraffe_gpui::MouseButton::Left), none);
    let k = key(vcx);
    assert_eq!((k.t, k.v), (1.25, 0.5), "preview snaps mid-drag");
    vcx.simulate_modifiers_change(shift);
    let k = key(vcx);
    assert!(
        (k.t - 1.36).abs() < 0.02 && (k.v - 0.42).abs() < 0.02,
        "shift frees: {k:?}"
    );
    vcx.simulate_modifiers_change(none);
    assert_eq!(
        (key(vcx).t, key(vcx).v),
        (1.25, 0.5),
        "releasing shift re-snaps"
    );
    let preview = key(vcx);
    vcx.simulate_mouse_up(mid, guiraffe_gpui::MouseButton::Left, none);
    assert_eq!(key(vcx), preview, "the committed edit is the last preview");
}

// --- BarCurveView keyboard editing (#251) ------------------------------------------

fn bars_with_events(
    cx: &mut TestAppContext,
    steps: Option<usize>,
) -> (
    Entity<BarCurveView>,
    Rc<std::cell::RefCell<Vec<BarEvent>>>,
    &mut VisualTestContext,
) {
    let events: Rc<std::cell::RefCell<Vec<BarEvent>>> = Rc::default();
    let log = events.clone();
    let (view, _, vcx) = mount(cx, move |cx| {
        let mut model = BarCurve::new(512, 0., 1.);
        model.set_steps(steps);
        let view = BarCurveView::new(model, cx);
        cx.subscribe(&view, move |_, e: &BarEvent, _| {
            log.borrow_mut().push(e.clone())
        })
        .detach();
        view
    });
    vcx.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).focus_handle(cx).focus(w, cx);
    });
    vcx.run_until_parked();
    (view, events, vcx)
}

fn held_key(vcx: &mut VisualTestContext, key: &'static str) {
    let keystroke = guiraffe_gpui::Keystroke::parse(key).unwrap_or_else(|_| panic!("a key"));
    vcx.update(move |w, cx| {
        w.dispatch_event(
            guiraffe_gpui::PlatformInput::KeyDown(guiraffe_gpui::KeyDownEvent {
                keystroke,
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        );
    });
}

#[guiraffe_gpui::test]
fn bar_keys_move_along_the_row_and_home_end_jump(cx: &mut TestAppContext) {
    let (view, events, vcx) = bars_with_events(cx, None);
    let focused = |vcx: &mut VisualTestContext| vcx.update(|_, cx| view.read(cx).focused_bar());
    vcx.simulate_keystrokes("right");
    assert_eq!(
        focused(vcx),
        Some(0),
        "the first arrow lands on the first bar"
    );
    vcx.simulate_keystrokes("right right left");
    assert_eq!(focused(vcx), Some(1));
    vcx.simulate_keystrokes("end");
    assert_eq!(focused(vcx), Some(511));
    vcx.simulate_keystrokes("right");
    assert_eq!(focused(vcx), Some(511), "stays at the end");
    vcx.simulate_keystrokes("home");
    assert_eq!(focused(vcx), Some(0));
    assert!(events.borrow().is_empty(), "navigation changes nothing");
}

#[guiraffe_gpui::test]
fn bar_nudges_are_one_change_per_press_and_per_repeat(cx: &mut TestAppContext) {
    let (view, events, vcx) = bars_with_events(cx, Some(8));
    vcx.simulate_keystrokes("right right up");
    for _ in 0..3 {
        held_key(vcx, "up");
    }
    vcx.simulate_keystrokes("down");
    let changes: Vec<_> = events.borrow().iter().map(|e| e.changed.clone()).collect();
    assert_eq!(
        changes,
        vec![1..2; 5],
        "one event (one undo step) per press and repeat"
    );
    let v = vcx.update(|_, cx| view.read(cx).model().values()[1]);
    assert!(
        (v - 3. / 8.).abs() < 1e-9,
        "four steps up, one down, quantised: {v}"
    );
    // Read-only: keys still navigate but change nothing.
    vcx.update(|_, cx| view.update(cx, |v, cx| v.set_editable(false, cx)));
    vcx.simulate_keystrokes("up left");
    assert_eq!(events.borrow().len(), 5);
    assert_eq!(vcx.update(|_, cx| view.read(cx).focused_bar()), Some(0));
}
