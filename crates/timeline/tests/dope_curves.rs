//! `DopeCurves`, the dope sheet's graph mode (#181–#185): one store and one selection with
//! the sheet, pointer edits as bus actions with their source, handles, the draw and erase
//! tools, value axes and framing.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::{
    apply,
    protocol::{ActionBus, ActionCall, ActionError, Group, Interceptor, Source},
};
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement,
    Pixels, Point, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_state::Store;

use guiraffe_geometry::axis::{LogAxis, TimeFormat, ValueAxis};
use guiraffe_timeline::{
    CurveTool, DopeCurves, DopeCurvesEvent, Interp,
    dope_sheet::{
        ChannelId, DopeChange, DopeChannel, DopeDoc, DopeKey, DopeSheet, HandleSide, KeyRef,
        ValueBounds, dope_store,
    },
};

/// Cutoff (10): 0..10, keys at 0 (Bezier), 1 and 2. Freq (20): 20 Hz .. 20 kHz, one key.
fn doc() -> DopeDoc {
    DopeDoc::new(vec![
        DopeChannel::value(
            10,
            "Cutoff",
            vec![
                DopeKey::new(1, 0.0, 0.0, Interp::Bezier),
                DopeKey::new(2, 1.0, 10.0, Interp::Linear),
                DopeKey::new(3, 2.0, 4.0, Interp::Linear),
            ],
            ValueBounds::new(0.0, 10.0),
        ),
        DopeChannel::value(
            20,
            "Freq",
            vec![DopeKey::new(4, 0.5, 200.0, Interp::Linear)],
            ValueBounds::new(20.0, 20_000.0),
        ),
    ])
}

struct Host {
    sheet: Entity<DopeSheet>,
    curves: Entity<DopeCurves>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(150.)).flex_none().child(self.sheet.clone()))
            .child(div().flex_1().child(self.curves.clone()))
    }
}

#[derive(Default)]
struct Log {
    actions: RefCell<Vec<(Source, String)>>,
    groups: RefCell<usize>,
}
struct Recorder(Rc<Log>);
impl Interceptor for Recorder {
    fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
        self.0
            .actions
            .borrow_mut()
            .push((call.source(), call.action().name.to_string()));
        Ok(())
    }
    fn begin_group(&self, _: &Group<'_>, _: &App) {
        *self.0.groups.borrow_mut() += 1;
    }
}

struct Mounted<'a> {
    sheet: Entity<DopeSheet>,
    curves: Entity<DopeCurves>,
    store: Store<DopeDoc>,
    log: Rc<Log>,
    events: Rc<RefCell<Vec<DopeCurvesEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let log = Rc::new(Log::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = dope_store(doc(), 50, cx);
        let sheet = DopeSheet::with_store(store.clone(), TimeFormat::Frames(10.), 4.0, cx);
        let curves = DopeCurves::for_sheet(&sheet, cx);
        curves.update(cx, |c, cx| {
            c.set_focusable(true, cx);
            // Freq reads on a log axis; Cutoff stays linear.
            c.set_value_axes(
                Some(Rc::new(|c: &DopeChannel| {
                    (c.id == ChannelId(20)).then(|| Rc::new(LogAxis::new(1.0)) as Rc<dyn ValueAxis>)
                })),
                cx,
            );
        });
        DopeCurves::register(&curves, "automation/curves", window, cx);
        ActionBus::add_interceptor_in(Rc::new(Recorder(log.clone())), window, cx);
        let ev = events.clone();
        cx.subscribe(&curves, move |_, _, e: &DopeCurvesEvent, _| {
            ev.borrow_mut().push(e.clone())
        })
        .detach();
        parts = Some((sheet.clone(), curves.clone(), store));
        Host { sheet, curves }
    });
    vcx.simulate_resize(size(px(1000.), px(700.)));
    vcx.run_until_parked();
    let (sheet, curves, store) = parts.expect("mounted");
    // Frame 0..4 s now the graph has its width.
    vcx.update(|_, cx| curves.update(cx, |c, cx| c.frame_time(0.0, 4.0, cx)));
    vcx.run_until_parked();
    Mounted {
        sheet,
        curves,
        store,
        log,
        events,
        vcx,
    }
}

impl Mounted<'_> {
    fn body(&mut self) -> Bounds<Pixels> {
        self.vcx
            .debug_bounds("dope-curves-body")
            .expect("graph body")
    }
    fn window_point(&mut self, (x, y): (f64, f64)) -> Point<Pixels> {
        self.body().origin + point(px(x as f32), px(y as f32))
    }
    fn key(&mut self, channel: u64, key: u64) -> Point<Pixels> {
        let at = self.vcx.update(|_, cx| {
            self.curves
                .read(cx)
                .key_point(KeyRef::new(channel, key), cx)
        });
        let at = at.expect("key shown");
        self.window_point(at)
    }
    fn doc(&mut self) -> DopeDoc {
        self.vcx
            .update(|_, cx| self.store.state(cx).as_ref().clone())
    }
    fn names(&self) -> Vec<String> {
        self.log
            .actions
            .borrow()
            .iter()
            .map(|(_, n)| n.clone())
            .collect()
    }
    fn click(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.vcx.simulate_click(p, modifiers);
        self.vcx.run_until_parked();
    }
    fn stroke(&mut self, points: &[Point<Pixels>], modifiers: Modifiers) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        self.vcx
            .simulate_mouse_down(*first, MouseButton::Left, modifiers);
        for p in &points[1..] {
            self.vcx
                .simulate_mouse_move(*p, Some(MouseButton::Left), modifiers);
        }
        self.vcx
            .simulate_mouse_up(*last, MouseButton::Left, modifiers);
        self.vcx.run_until_parked();
    }
    fn drag(&mut self, a: Point<Pixels>, b: Point<Pixels>, modifiers: Modifiers) {
        let mid = point((a.x + b.x) / 2., (a.y + b.y) / 2.);
        self.stroke(&[a, mid, b], modifiers);
    }
    fn tool(&mut self, tool: CurveTool) {
        self.vcx
            .update(|_, cx| self.curves.update(cx, |c, cx| c.set_tool(tool, cx)));
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Default::default()
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_graph_shares_the_sheets_selection(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let p = m.key(10, 2);
    m.click(p, Modifiers::default());
    let p = m.key(20, 4);
    m.click(p, shift());
    let selected: Vec<KeyRef> = m.vcx.update(|_, cx| m.sheet.read(cx).selected_keys(cx));
    assert_eq!(selected, [KeyRef::new(10, 2), KeyRef::new(20, 4)]);
    // Shift-click again toggles it out.
    let p = m.key(20, 4);
    m.click(p, shift());
    assert_eq!(
        m.doc().selection.iter().copied().collect::<Vec<_>>(),
        [KeyRef::new(10, 2)]
    );
    // A box around keys 2 and 3 selects both (the box starts on empty graph).
    let (a, b) = (m.key(10, 2), m.key(10, 3));
    let (a, b) = (a - point(px(20.), px(20.)), b + point(px(20.), px(20.)));
    m.drag(a, b, Modifiers::default());
    assert_eq!(
        m.doc().selection.iter().copied().collect::<Vec<_>>(),
        [KeyRef::new(10, 2), KeyRef::new(10, 3)]
    );
    assert!(
        m.log
            .actions
            .borrow()
            .iter()
            .all(|(s, n)| *s == Source::Pointer && n == "select")
    );
    assert!(
        m.events
            .borrow()
            .iter()
            .all(|e| e.source == Source::Pointer && e.change == DopeChange::SelectionChanged)
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn dragging_keys_moves_time_and_value_as_one_undoable_action(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let p = m.key(10, 3);
    m.click(p, Modifiers::default());
    // Half a second later and to the value 6 on Cutoff's linear 0..10 axis.
    let h = f64::from(f32::from(m.body().size.height));
    let target = m.vcx.update(|_, cx| {
        let c = m.curves.read(cx);
        // Graph units: 0.6 is the value 6 on 0..10.
        let (lo, hi) = c.value_window();
        (c.axis().x(2.5), (hi - 0.6) / (hi - lo) * h)
    });
    let (a, b) = (m.key(10, 3), m.window_point(target));
    m.drag(a, b, Modifiers::default());
    let k = m.doc().key(KeyRef::new(10, 3)).map(|k| k.key);
    let k = k.expect("key 3");
    assert!((k.t - 2.5).abs() < 1e-9, "snapped to frames: {}", k.t);
    assert!((k.v - 6.0).abs() < 0.05, "value {}", k.v);
    assert_eq!(m.names(), ["select", "move_keys"]);
    assert_eq!(*m.log.groups.borrow(), 2, "each commit is one batch");
    assert!(matches!(
        m.events.borrow().last(),
        Some(DopeCurvesEvent {
            change: DopeChange::KeysMoved { .. },
            source: Source::Pointer
        })
    ));
    // One undo step restores time and value.
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.doc().key(KeyRef::new(10, 3)).map(|k| (k.key.t, k.key.v)),
        Some((2.0, 4.0))
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn selected_bezier_keys_show_handles_that_drag_through_the_host_clamp(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.update(|_, cx| {
        m.curves.update(cx, |c, cx| {
            // The host keeps handles at or below the key's value.
            c.set_handle_clamp(
                Some(Rc::new(|_, _, _, (dt, dv): (f64, f64)| (dt, dv.min(0.0)))),
                cx,
            )
        })
    });
    // Unselected: no handle. Selected keys 1 and 2 both show theirs (the Bezier segment
    // between them: key 1's out handle and key 2's in handle).
    let none = m.vcx.update(|_, cx| {
        m.curves
            .read(cx)
            .handle_point(KeyRef::new(10, 1), HandleSide::Out, cx)
    });
    assert!(none.is_none());
    let p = m.key(10, 1);
    m.click(p, Modifiers::default());
    let p = m.key(10, 2);
    m.click(p, shift());
    let (out1, in2, out2) = m.vcx.update(|_, cx| {
        let c = m.curves.read(cx);
        (
            c.handle_point(KeyRef::new(10, 1), HandleSide::Out, cx),
            c.handle_point(KeyRef::new(10, 2), HandleSide::In, cx),
            c.handle_point(KeyRef::new(10, 2), HandleSide::Out, cx),
        )
    });
    assert!(out1.is_some() && in2.is_some());
    assert!(out2.is_none(), "key 2's next segment is linear");
    // Drag key 1's out handle up and right: the clamp keeps it flat.
    let grip = m.window_point(out1.expect("out handle"));
    m.drag(grip, grip + point(px(30.), px(-60.)), Modifiers::default());
    let key = m.doc().key(KeyRef::new(10, 1)).map(|k| k.key);
    let key = key.expect("key 1");
    assert!(
        key.out_handle.0 > 1.0 / 3.0,
        "moved later: {:?}",
        key.out_handle
    );
    assert_eq!(key.out_handle.1, 0.0, "clamped by the host");
    assert_eq!(m.names().last().map(String::as_str), Some("move_handle"));
    assert!(matches!(
        m.events.borrow().last(),
        Some(DopeCurvesEvent {
            change: DopeChange::HandleMoved {
                side: HandleSide::Out,
                ..
            },
            ..
        })
    ));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn drawing_writes_one_simplified_snapped_stroke(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.update(|_, cx| {
        m.curves
            .update(cx, |c, cx| c.set_active(Some(ChannelId(10)), cx))
    });
    m.tool(CurveTool::Draw);
    // A straight diagonal from 2.5 s to 3.5 s, drawn as 20 points: two keys survive.
    let (x0, x1) = m.vcx.update(|_, cx| {
        let a = *m.curves.read(cx).axis();
        (a.x(2.5), a.x(3.5))
    });
    let points: Vec<Point<Pixels>> = (0..=20)
        .map(|i| {
            let f = f64::from(i) / 20.0;
            m.window_point((x0 + (x1 - x0) * f, 300.0 - 200.0 * f))
        })
        .collect();
    m.stroke(&points, Modifiers::default());
    let keys: Vec<(f64, f64)> = m
        .doc()
        .channel(ChannelId(10))
        .map(|c| c.curve.keys().iter().map(|k| (k.key.t, k.key.v)).collect())
        .unwrap_or_default();
    assert_eq!(keys.len(), 5, "three old keys and two drawn: {keys:?}");
    assert_eq!(keys[3].0, 2.5);
    assert_eq!(keys[4].0, 3.5);
    assert!(keys[4].1 > keys[3].1, "drawn rising");
    assert_eq!(m.names(), ["draw_keys"]);
    // Shift draws a ramp: a wiggly stroke over 0.5..1.5 s becomes its two ends, and
    // replaces key 2 in that span.
    let (x0, x1) = m.vcx.update(|_, cx| {
        let a = *m.curves.read(cx).axis();
        (a.x(0.5), a.x(1.5))
    });
    let wiggle: Vec<Point<Pixels>> = (0..=10)
        .map(|i| {
            let f = f64::from(i) / 10.0;
            let y = if i % 2 == 0 { 100.0 } else { 250.0 };
            m.window_point((x0 + (x1 - x0) * f, y))
        })
        .collect();
    m.stroke(&wiggle, shift());
    let doc = m.doc();
    let c = doc.channel(ChannelId(10)).expect("cutoff");
    let times: Vec<f64> = c.curve.keys().iter().map(|k| k.key.t).collect();
    assert_eq!(times, [0.0, 0.5, 1.5, 2.0, 2.5, 3.5]);
    assert!(
        doc.key(KeyRef::new(10, 2)).is_none(),
        "key 2 was in the span"
    );
    assert!(matches!(
        m.events.borrow().last(),
        Some(DopeCurvesEvent {
            change: DopeChange::KeysDrawn { removed, .. },
            ..
        }) if removed == &[KeyRef::new(10, 2)]
    ));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn erasing_removes_the_keys_a_sweep_crosses_in_one_action(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.tool(CurveTool::Erase);
    let (a, b) = (m.key(10, 2), m.key(10, 3));
    // Through keys 2 and 3, well clear of key 1.
    m.stroke(
        &[a - point(px(30.), px(0.)), a, b, b + point(px(30.), px(0.))],
        Modifiers::default(),
    );
    let doc = m.doc();
    assert!(doc.key(KeyRef::new(10, 2)).is_none());
    assert!(doc.key(KeyRef::new(10, 3)).is_none());
    assert!(doc.key(KeyRef::new(10, 1)).is_some());
    assert_eq!(m.names(), ["remove_keys"]);
    // A sweep over nothing sends nothing.
    let empty = m.window_point((5.0, 5.0));
    m.stroke(
        &[empty, empty + point(px(10.), px(0.))],
        Modifiers::default(),
    );
    assert_eq!(m.names().len(), 1);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn log_axis_places_keys_by_their_taper_and_frames_selected_keys(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    // 200 Hz is one third of the way up a 20 Hz .. 20 kHz log range.
    let (window, y, lo, hi) = m.vcx.update(|_, cx| {
        let c = m.curves.read(cx);
        let (lo, hi) = c.value_window();
        let y = c.key_point(KeyRef::new(20, 4), cx).expect("freq key").1;
        (c.channel_value_window(ChannelId(20), cx), y, lo, hi)
    });
    let h = f64::from(f32::from(m.body().size.height));
    let unit = hi - (y / h) * (hi - lo);
    assert!((unit - 1.0 / 3.0).abs() < 1e-6, "unit {unit}");
    let (bottom, top) = window.expect("freq window");
    assert!(
        bottom < 20.0 && top > 20_000.0,
        "the margin extends the range"
    );
    // F frames the selection: keys 2 and 3 fill the view in time and value.
    let p = m.key(10, 2);
    m.click(p, Modifiers::default());
    let p = m.key(10, 3);
    m.click(p, shift());
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(m.curves.read(cx), cx);
        handle.focus(window, cx);
    });
    m.vcx.simulate_keystrokes("f");
    let (axis, window) = m.vcx.update(|_, cx| {
        let c = m.curves.read(cx);
        (*c.axis(), c.channel_value_window(ChannelId(10), cx))
    });
    assert!(axis.start < 1.0 && axis.start > 0.9, "start {}", axis.start);
    assert!(axis.end() > 2.0 && axis.end() < 2.1, "end {}", axis.end());
    let (bottom, top) = window.expect("cutoff window");
    assert!(bottom < 4.0 && bottom > 3.5 && top > 10.0 && top < 10.5);
    // Home frames the host's range and the full value range.
    m.vcx
        .update(|_, cx| m.curves.update(cx, |c, _| c.set_home(Some((0.0, 8.0)))));
    m.vcx.simulate_keystrokes("home");
    let axis = m.vcx.update(|_, cx| *m.curves.read(cx).axis());
    assert!(axis.start < 0.0 && axis.end() > 8.0 && axis.end() < 8.5);
    assert_eq!(
        m.vcx.update(|_, cx| m.curves.read(cx).value_window()),
        (-0.05, 1.05)
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_host_evaluator_draws_and_sheet_edits_reach_the_graph(cx: &mut TestAppContext) {
    let m = mount(cx);
    let calls = Rc::new(std::cell::Cell::new(0usize));
    let counted = calls.clone();
    m.vcx.update(|_, cx| {
        m.curves.update(cx, |c, cx| {
            c.set_evaluator(
                Some(Rc::new(move |ch: &DopeChannel, t| {
                    counted.set(counted.get() + 1);
                    ch.curve.value_at(t)
                })),
                cx,
            )
        })
    });
    m.vcx.run_until_parked();
    assert!(calls.get() > 0, "the graph samples the host's evaluator");
    // An edit on the sheet's side (the same store) reaches the graph.
    m.vcx.update(|_, cx| {
        m.sheet.update(cx, |s, cx| {
            s.perform(
                guiraffe_timeline::dope_sheet::DopeAction::SetKeyValue {
                    key: KeyRef::new(10, 3),
                    value: 9.0,
                },
                cx,
            )
            .ok();
        })
    });
    m.vcx.run_until_parked();
    let y = m.vcx.update(|_, cx| {
        m.curves
            .read(cx)
            .key_point(KeyRef::new(10, 3), cx)
            .map(|p| p.1)
    });
    let y2 = m.vcx.update(|_, cx| {
        m.curves
            .read(cx)
            .key_point(KeyRef::new(10, 2), cx)
            .map(|p| p.1)
    });
    assert!(y > y2, "9 sits just below 10");
    assert!(
        m.events.borrow().is_empty(),
        "the graph emits only its own edits"
    );
}

#[guiraffe_gpui::test]
fn a_cached_graph_is_not_redrawn_when_a_sibling_changes(cx: &mut TestAppContext) {
    use guiraffe_gpui::StyleRefinement;
    struct Sibling(u32);
    impl Render for Sibling {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.0.to_string())
        }
    }
    struct Root {
        curves: Entity<DopeCurves>,
        sibling: Entity<Sibling>,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    self.curves
                        .clone()
                        .cached(StyleRefinement::default().w_full().h(px(300.))),
                )
                .child(self.sibling.clone())
        }
    }
    cx.update(|cx| {
        guiraffe_components::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let calls = Rc::new(std::cell::Cell::new(0usize));
    let counted = calls.clone();
    let (root, window) = cx.add_window_view(move |_, cx| {
        let store = dope_store(doc(), 10, cx);
        let curves = DopeCurves::new(store, TimeFormat::Seconds, 4.0, cx);
        curves.update(cx, |c, cx| {
            c.set_evaluator(
                Some(Rc::new(move |ch: &DopeChannel, t| {
                    counted.set(counted.get() + 1);
                    ch.curve.value_at(t)
                })),
                cx,
            )
        });
        Root {
            curves,
            sibling: cx.new(|_| Sibling(0)),
        }
    });
    window.run_until_parked();
    let initial = calls.get();
    assert!(initial > 0);
    let sibling = root.read_with(window, |root, _| root.sibling.clone());
    sibling.update(window, |s, cx| {
        s.0 += 1;
        cx.notify();
    });
    window.run_until_parked();
    assert_eq!(calls.get(), initial, "the graph was not sampled again");
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_public_hit_test_agrees_with_what_a_press_grabs(cx: &mut TestAppContext) {
    use guiraffe_components::hit::HitTest;
    use guiraffe_timeline::DopeCurvesHit;
    let mut m = mount(cx);
    let body = m.body();
    let p = m.key(10, 2);
    let curves = m.curves.clone();
    let hit = m
        .vcx
        .update(|_, cx| curves.read(cx).hit(p - body.origin, cx));
    assert_eq!(hit, Some(DopeCurvesHit::Key(KeyRef::new(10, 2))));
    m.click(p, Modifiers::default());
    let selected: Vec<KeyRef> = m.vcx.update(|_, cx| m.sheet.read(cx).selected_keys(cx));
    assert_eq!(selected, [KeyRef::new(10, 2)]);
    let far = point(px(1.), px(1.));
    let hit = m.vcx.update(|_, cx| curves.read(cx).hit(far, cx));
    assert_eq!(hit, Some(DopeCurvesHit::Empty));
    let (a, b) = (m.key(10, 2), m.key(10, 3));
    let rect = Bounds::from_corners(
        a - point(px(5.), px(5.)) - body.origin,
        b + point(px(5.), px(5.)) - body.origin,
    );
    let mut out = Vec::new();
    m.vcx
        .update(|_, cx| curves.read(cx).hits_in(rect, cx, &mut out));
    assert!(out.contains(&DopeCurvesHit::Key(KeyRef::new(10, 2))));
    assert!(out.contains(&DopeCurvesHit::Key(KeyRef::new(10, 3))));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn adjusted_drag_commits_the_preview_and_can_bypass_frame_snap(cx: &mut TestAppContext) {
    use std::cell::Cell;
    let mut m = mount(cx);
    let key = KeyRef::new(10, 3);
    let limit = Rc::new(Cell::new(2.25_f64));
    let preview = Rc::new(Cell::new(0.));
    m.vcx.update(|_, cx| {
        m.curves.update(cx, |c, cx| {
            let limit = limit.clone();
            c.set_key_drag_adjuster(Some(Rc::new(move |doc, drag, proposed| {
                assert_eq!(drag.anchor, key);
                let raw = doc.key(proposed.key).expect("dragged key").key.t + drag.delta_time;
                let t = if drag.modifiers.alt {
                    raw
                } else {
                    (raw * 4.).round() / 4.
                };
                (t.min(limit.get()), proposed.v)
            })));
            let preview = preview.clone();
            c.set_evaluator(
                Some(Rc::new(move |ch, time| {
                    if ch.id == key.channel {
                        preview.set(ch.curve.key(key.key).expect("preview key").key.t);
                    }
                    ch.curve.value_at(time)
                })),
                cx,
            );
        });
    });
    let p = m.key(10, 3);
    let target = |m: &mut Mounted<'_>, t| {
        let x = m.vcx.update(|_, cx| m.curves.read(cx).axis().x(t));
        point(m.body().origin.x + px(x as f32), p.y)
    };
    let to = target(&mut m, 2.61);
    m.vcx
        .simulate_mouse_down(p, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    assert_eq!(preview.get(), 2.25);
    assert_eq!(m.doc().key(key).expect("stored key").key.t, 2.);
    limit.set(4.);
    m.vcx
        .simulate_mouse_up(to, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(m.doc().key(key).expect("committed key").key.t, 2.25);
    let start = m.key(10, 3);
    let end = target(&mut m, 2.57);
    m.drag(
        start,
        end,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    let committed = m.doc().key(key).expect("unsnapped key").key.t;
    assert!((committed - 2.57).abs() < 1e-5, "{committed}");
    assert_eq!(m.names(), ["select", "move_keys", "move_keys"]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn graph_handler_captures_before_selection_through_release_or_escape(cx: &mut TestAppContext) {
    use guiraffe_components::gesture::GestureStep;
    let mut m = mount(cx);
    let steps = Rc::new(RefCell::new(Vec::new()));
    m.vcx.update(|_, cx| {
        m.curves.update(cx, |c, _| {
            let steps = steps.clone();
            c.set_content_handler(Some(Rc::new(move |step, _, _| {
                steps.borrow_mut().push(step.clone());
                matches!(step, GestureStep::Press(p) if !p.modifiers.shift)
            })));
        });
    });
    let p = m.key(10, 3);
    let outside = point(p.x, m.body().origin.y - px(20.));
    m.drag(p, outside, Default::default());
    assert!(matches!(steps.borrow().last(), Some(GestureStep::End(d)) if d.position.y < px(0.)));
    m.vcx
        .simulate_mouse_down(p, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(outside, Some(MouseButton::Left), Default::default());
    m.vcx.simulate_keystrokes("escape");
    m.vcx
        .simulate_mouse_up(outside, MouseButton::Left, Default::default());
    assert!(matches!(
        steps.borrow().last(),
        Some(GestureStep::Cancel(_))
    ));
    assert!(m.names().is_empty());
    assert!(m.doc().selection.is_empty());
    m.click(p, shift());
    assert_eq!(m.names(), ["select"]);
    assert!(m.doc().selection.contains(&KeyRef::new(10, 3)));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn gutter_aligns_graph_layers_ruler_and_input(cx: &mut TestAppContext) {
    use guiraffe_timeline::{Ink, Layer, Primitive, plot::PlotContext};
    use std::cell::Cell;
    #[derive(Default)]
    struct Shade {
        header: Cell<f64>,
        body: Cell<f64>,
    }
    struct Bands(Rc<Shade>);
    impl Layer for Bands {
        fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
            if p.header {
                self.0.header.set(p.x.width);
                return;
            }
            self.0.body.set(p.x.width);
            for t in [0., 2.] {
                out.push(Primitive::Rect {
                    x: p.x.x(t),
                    y: 0.,
                    w: p.x.x(t + 0.5) - p.x.x(t),
                    h: p.height,
                    ink: Ink::Recess,
                });
            }
        }
    }
    let mut m = mount(cx);
    let before = m.body();
    let shade = Rc::new(Shade::default());
    m.vcx.update(|_, cx| {
        m.curves.update(cx, |c, cx| {
            c.set_gutter(px(80.), cx);
            c.add_layer(Bands(shade.clone()), cx);
        })
    });
    m.vcx.run_until_parked();
    let after = m.body();
    assert_eq!(after.origin.x, before.origin.x + px(80.));
    assert_eq!(after.size.width, before.size.width - px(80.));
    assert_eq!(shade.header.get(), shade.body.get());
    assert_eq!(shade.body.get(), f64::from(f32::from(after.size.width)));
    let key = m.key(10, 3);
    m.click(key, Default::default());
    assert!(m.doc().selection.contains(&KeyRef::new(10, 3)));
    m.vcx
        .update(|_, cx| m.curves.update(cx, |c, cx| c.set_gutter(px(0.), cx)));
    m.vcx.run_until_parked();
    assert_eq!(m.body(), before);
}
