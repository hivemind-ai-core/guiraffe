//! `DopeSheet` editing (#191): segment selection, hover, the transform box, the row
//! geometry, the modifier and key maps, and copy/paste.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::{
    apply,
    protocol::{Action, ActionBus, ActionError, ControlId, Group, Interceptor, Outcome, Source},
};
use guiraffe_gpui::{
    Bounds, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Point,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_state::Store;

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{
    Interp,
    dope_sheet::{
        ChannelId, DopeChannel, DopeCommand, DopeDoc, DopeEvent, DopeHover, DopeKey, DopeKeyMap,
        DopeModifiers, DopeSheet, KeyRef, ROW_H, ValueBounds, dope_store,
    },
    dope_store::{SetDopeSelection, SetPlayhead},
};

struct Root(Entity<DopeSheet>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// Value channels 10 (keys 1, 2, 3 at 0, 1, 2) and 20 (keys 4, 5 at 0.5, 1.5), and a marker
/// channel 30 (key 6 at 3).
fn doc() -> DopeDoc {
    let b = ValueBounds::new(0.0, 10.0);
    DopeDoc::new(vec![
        DopeChannel::value(
            10,
            "Cutoff",
            vec![
                DopeKey::new(1, 0.0, 0.0, Interp::Linear),
                DopeKey::new(2, 1.0, 10.0, Interp::Linear),
                DopeKey::new(3, 2.0, 4.0, Interp::Linear),
            ],
            b,
        ),
        DopeChannel::value(
            20,
            "Gain",
            vec![
                DopeKey::new(4, 0.5, 2.0, Interp::Linear),
                DopeKey::new(5, 1.5, 6.0, Interp::Linear),
            ],
            b,
        ),
        DopeChannel::keys(30, "Notes", vec![DopeKey::new(6, 3.0, 0.0, Interp::Linear)]),
    ])
}

#[derive(Default)]
struct Log {
    actions: RefCell<Vec<(Source, String)>>,
    groups: RefCell<usize>,
}
struct Recorder(Rc<Log>);
impl Interceptor for Recorder {
    fn before(
        &self,
        _: ControlId,
        a: &Action,
        s: Source,
        _: &Window,
        _: &guiraffe_gpui::App,
    ) -> Result<(), ActionError> {
        self.0.actions.borrow_mut().push((s, a.name.to_string()));
        Ok(())
    }
    fn after(
        &self,
        _: ControlId,
        _: &Action,
        _: Source,
        _: &Result<Outcome, ActionError>,
        _: &Window,
        _: &guiraffe_gpui::App,
    ) {
    }
    fn begin_group(&self, _: Group, _: &Window, _: &guiraffe_gpui::App) {
        *self.0.groups.borrow_mut() += 1;
    }
}

struct Mounted<'a> {
    sheet: Entity<DopeSheet>,
    store: Store<DopeDoc>,
    log: Rc<Log>,
    events: Rc<RefCell<Vec<DopeEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_gpui::component::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let log = Rc::new(Log::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = dope_store(doc(), 50, cx);
        let sheet = DopeSheet::with_store(store.clone(), TimeFormat::Frames(10.), 8.0, cx);
        DopeSheet::register(&sheet, "automation", window, cx);
        ActionBus::add_interceptor(Rc::new(Recorder(log.clone())), window, cx);
        let ev = events.clone();
        cx.subscribe(&sheet, move |_, _, e: &DopeEvent, _| {
            ev.borrow_mut().push(e.clone())
        })
        .detach();
        parts = Some((sheet.clone(), store));
        Root(sheet)
    });
    vcx.simulate_resize(size(px(1000.), px(400.)));
    vcx.run_until_parked();
    let (sheet, store) = parts.expect("mounted");
    Mounted {
        sheet,
        store,
        log,
        events,
        vcx,
    }
}

impl Mounted<'_> {
    fn body(&mut self) -> Bounds<Pixels> {
        self.vcx.debug_bounds("dope-body").expect("dope body")
    }
    fn x(&mut self, t: f64) -> f32 {
        self.vcx.update(|_, cx| self.sheet.read(cx).axis().x(t)) as f32
    }
    /// Window point at time `t` in row `row`, `dx` px further right.
    fn at(&mut self, t: f64, row: usize, dx: f32) -> Point<Pixels> {
        let body = self.body();
        let x = self.x(t) + dx;
        body.origin + point(px(x), px(row as f32 * ROW_H + ROW_H / 2.))
    }
    fn doc(&mut self) -> DopeDoc {
        self.vcx
            .update(|_, cx| self.store.state(cx).as_ref().clone())
    }
    fn update<R>(&mut self, f: impl FnOnce(&mut DopeSheet, &mut Context<DopeSheet>) -> R) -> R {
        let r = self.vcx.update(|_, cx| self.sheet.update(cx, f));
        self.vcx.run_until_parked();
        r
    }
    fn click(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.vcx.simulate_click(p, modifiers);
        self.vcx.run_until_parked();
    }
    fn press(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.vcx
            .simulate_mouse_down(p, MouseButton::Left, modifiers);
        self.vcx.run_until_parked();
    }
    fn move_to(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.vcx
            .simulate_mouse_move(p, Some(MouseButton::Left), modifiers);
        self.vcx.run_until_parked();
    }
    fn release(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.vcx.simulate_mouse_up(p, MouseButton::Left, modifiers);
        self.vcx.run_until_parked();
    }
    fn times(&mut self, channel: u64) -> Vec<f64> {
        self.doc()
            .channel(ChannelId(channel))
            .map(|c| c.curve.keys().iter().map(|k| k.key.t).collect())
            .unwrap_or_default()
    }
    /// Key times the sheet draws on display row `row` (a preview during a drag).
    fn shown(&mut self, row: usize) -> Vec<f64> {
        self.vcx.update(|_, cx| {
            self.sheet
                .read(cx)
                .channels()
                .get(row)
                .map(|c| c.keys().to_vec())
                .unwrap_or_default()
        })
    }
    fn names(&self) -> Vec<String> {
        self.log
            .actions
            .borrow()
            .iter()
            .map(|(_, n)| n.clone())
            .collect()
    }
    fn focus(&mut self) {
        self.vcx.update(|window, cx| {
            let handle = guiraffe_gpui::Focusable::focus_handle(self.sheet.read(cx), cx);
            handle.focus(window, cx);
        });
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Default::default()
    }
}

fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Default::default()
    }
}

fn k(c: u64, key: u64) -> KeyRef {
    KeyRef::new(c, key)
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn clicking_a_segment_selects_it_and_a_drag_from_it_is_a_box(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    // A key is selected first: a plain segment click replaces it.
    m.vcx
        .update(|_, cx| m.store.dispatch(SetDopeSelection(vec![k(30, 6)]), cx));
    m.vcx.run_until_parked();
    let p = m.at(0.5, 0, 0.);
    m.click(p, Modifiers::default());
    let doc = m.doc();
    assert_eq!(
        doc.selected_segments.iter().copied().collect::<Vec<_>>(),
        [k(10, 1)]
    );
    assert!(doc.selection.is_empty());
    // Shift adds a segment on another row.
    let p = m.at(1.0, 1, 0.);
    m.click(p, shift());
    assert_eq!(m.doc().selected_segments.len(), 2);
    assert_eq!(
        m.vcx.update(|_, cx| m.sheet.read(cx).selected_segments(cx)),
        [k(10, 1), k(20, 4)]
    );
    let clicked: Vec<(KeyRef, bool, Source)> = m
        .events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            DopeEvent::SegmentClicked { key, add, source } => Some((*key, *add, *source)),
            _ => None,
        })
        .collect();
    assert_eq!(
        clicked,
        [
            (k(10, 1), false, Source::Pointer),
            (k(20, 4), true, Source::Pointer)
        ]
    );
    assert_eq!(m.names(), ["select_segments", "select_segments"]);
    // A drag that starts on a segment box-selects keys: here key 2 (t 1).
    let (a, b) = (m.at(0.6, 0, 0.), m.at(1.2, 0, 0.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    m.release(b, Modifiers::default());
    let doc = m.doc();
    assert_eq!(
        doc.selection.iter().copied().collect::<Vec<_>>(),
        [k(10, 2)]
    );
    assert!(doc.selected_segments.is_empty(), "a box replaces segments");
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn hover_follows_keys_and_segments_without_edits(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let hovered = |m: &mut Mounted| m.vcx.update(|_, cx| m.sheet.read(cx).hovered());
    let p = m.at(1.0, 0, 2.);
    m.vcx.simulate_mouse_move(p, None, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(hovered(&mut m), Some(DopeHover::Key(k(10, 2))));
    let p = m.at(1.5, 0, 0.);
    m.vcx.simulate_mouse_move(p, None, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(hovered(&mut m), Some(DopeHover::Segment(k(10, 2))));
    let p = m.at(2.5, 0, 0.);
    m.vcx.simulate_mouse_move(p, None, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(hovered(&mut m), None, "after the last key: no segment");
    assert!(m.events.borrow().is_empty());
    assert!(m.names().is_empty());
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_transform_box_previews_and_commits_one_scale_within_bounds(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.update(|_, cx| {
        m.store
            .dispatch(SetDopeSelection(vec![k(10, 1), k(10, 3)]), cx)
    });
    m.vcx.run_until_parked();
    // The right side sits 10 px right of the last key (t 2). Drag it to t 3: factor 1.5.
    let (a, b) = (m.at(2.0, 0, 10.), m.at(3.0, 0, 10.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    assert_eq!(m.shown(0), [0.0, 1.0, 3.0], "the keys preview the scale");
    assert_eq!(m.times(10), [0.0, 1.0, 2.0], "nothing committed yet");
    m.release(b, Modifiers::default());
    assert_eq!(m.times(10), [0.0, 1.0, 3.0]);
    assert_eq!(m.names(), ["scale_keys"]);
    assert_eq!(*m.log.groups.borrow(), 1, "one batch, one undo step");
    assert!(m.events.borrow().iter().any(|e| matches!(
        e,
        DopeEvent::KeysScaled { anchor, factor, .. } if *anchor == 0.0 && *factor == 1.5
    )));
    // Within bounds 0..3.375 the right side stops at the end (factor 1.125).
    m.update(|s, cx| s.set_time_bounds(Some((0.0, 3.375)), cx));
    let (a, b) = (m.at(3.0, 0, 10.), m.at(3.5, 0, 10.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    m.release(b, Modifiers::default());
    assert_eq!(m.times(10), [0.0, 1.0, 3.375]);
    // Off: the side is just a box select.
    m.update(|s, cx| s.set_transform_box(false, cx));
    let before = m.names().len();
    let (a, b) = (m.at(3.375, 0, 10.), m.at(3.375, 0, 30.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    m.release(b, Modifiers::default());
    assert_eq!(m.names()[before..], ["select"]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn row_rects_are_in_body_coordinates(cx: &mut TestAppContext) {
    let m = mount(cx);
    let (rect, offset, width) = m.vcx.update(|_, cx| {
        let s = m.sheet.read(cx);
        (s.row_rect(ChannelId(20), cx), s.offset(), s.axis().width)
    });
    let rect = rect.expect("row shows");
    assert_eq!(offset, 0.);
    assert_eq!(rect.origin, point(px(0.), px(ROW_H)));
    assert_eq!(rect.size, size(px(width as f32), px(ROW_H)));
    assert!(
        m.vcx
            .update(|_, cx| m.sheet.read(cx).row_rect(ChannelId(99), cx))
            .is_none()
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_duplicate_modifier_drag_drops_copies_and_keeps_the_originals(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.update(|s, cx| {
        s.set_modifiers(
            DopeModifiers {
                duplicate_drag: Some(guiraffe_geometry::Modifier::Alt),
                value_drag: None,
                ..Default::default()
            },
            cx,
        )
    });
    let (a, b) = (m.at(2.0, 0, 0.), m.at(2.5, 0, 0.));
    m.press(a, alt());
    m.move_to(b, alt());
    assert_eq!(
        m.shown(0),
        [0.0, 1.0, 2.0, 2.5],
        "originals stay, the copy follows"
    );
    m.release(b, alt());
    assert_eq!(m.times(10), [0.0, 1.0, 2.0, 2.5]);
    let copy = m
        .doc()
        .channel(ChannelId(10))
        .and_then(|c| c.curve.at_time(2.5).map(|k| (k.id, k.key.v)));
    assert!(copy.is_some_and(|(id, v)| id.0 > 6 && v == 4.0), "{copy:?}");
    assert_eq!(m.names(), ["select", "duplicate_keys"]);
    assert_eq!(
        m.vcx
            .update(|_, cx| m.sheet.read(cx).modifiers().value_drag),
        None
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_key_map_rebinds_unbinds_and_works_without_a_tab_stop(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    // Not a tab stop (never set_focusable): a host focuses it.
    m.focus();
    m.vcx
        .update(|_, cx| m.store.dispatch(SetDopeSelection(vec![k(10, 3)]), cx));
    m.vcx.run_until_parked();
    // Shift+Right nudges a second (10 frames), Right a frame.
    m.vcx.simulate_keystrokes("shift-right right");
    assert_eq!(m.times(10), [0.0, 1.0, 3.1]);
    // Rebind I to insert at the playhead; free Delete for the host.
    let mut map = DopeKeyMap::default();
    map.bind("i", DopeCommand::InsertAtPlayhead);
    map.unbind_command(DopeCommand::Delete);
    m.update(|s, cx| s.set_key_map(map, cx));
    m.vcx.update(|_, cx| m.store.dispatch(SetPlayhead(0.5), cx));
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("i delete");
    assert_eq!(
        m.times(10),
        [0.0, 0.5, 1.0, 3.1],
        "inserted; delete ignored"
    );
    assert!(m.names().iter().all(|n| n != "remove_keys"));
    assert!(
        m.log
            .actions
            .borrow()
            .iter()
            .all(|(s, _)| *s == Source::Keyboard)
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn copy_and_paste_keep_relative_timing(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.focus();
    // Keys 2 (t 1) and 3 (t 2) of channel 10: copy, then paste at the playhead (4) on the
    // cursor row, which is channel 20 after Down.
    m.vcx.update(|_, cx| {
        m.store
            .dispatch(SetDopeSelection(vec![k(10, 2), k(10, 3)]), cx);
        m.store.dispatch(SetPlayhead(4.0), cx);
    });
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("ctrl-c down ctrl-v");
    assert_eq!(
        m.times(20),
        [0.5, 1.5, 4.0, 5.0],
        "one channel: into the cursor row"
    );
    let values: Vec<f64> = m
        .doc()
        .channel(ChannelId(20))
        .map(|c| c.curve.keys().iter().map(|k| k.key.v).collect())
        .unwrap_or_default();
    assert_eq!(values, [2.0, 6.0, 10.0, 4.0]);
    assert_eq!(m.doc().selection.len(), 2, "the pasted keys are selected");
    assert_eq!(m.names(), ["paste_keys"]);
    assert!(
        m.events
            .borrow()
            .iter()
            .any(|e| matches!(e, DopeEvent::KeysPasted { keys } if keys.len() == 2))
    );
    // The host API keeps the source channels.
    let copied = m.update(|s, cx| s.copy_selected(cx));
    assert_eq!(copied.len(), 2);
    assert!(copied.iter().all(|(c, ..)| *c == ChannelId(20)));
    let pasted = m.update(|s, cx| {
        s.paste(
            vec![(
                ChannelId(30),
                0.0,
                guiraffe_timeline::Key::new(0., 0., Interp::Linear),
            )],
            6.0,
            cx,
        )
    });
    assert!(pasted.is_some());
    assert_eq!(m.times(30), [3.0, 6.0]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn gestures_keep_their_moves_and_release_outside_the_body(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let body = m.body();
    // Drag key 3 (t 2) out past the window's right edge and release it there.
    let a = m.at(2.0, 0, 0.);
    let out = point(body.right() + px(60.), a.y + px(40.));
    m.press(a, Modifiers::default());
    m.move_to(out, Modifiers::default());
    assert_eq!(m.times(10), [0.0, 1.0, 2.0], "a preview until the release");
    m.release(out, Modifiers::default());
    let moved = m.times(10);
    assert!(moved[2] > 3.5, "followed the pointer out: {moved:?}");
    assert_eq!(m.names(), ["select", "retime_keys"]);
    // A box from the marker row's empty right part, dragged out over the channel names:
    // it still selects, and the release out there ends it.
    let a = m.at(3.3, 2, 0.);
    let out = point(body.left() - px(40.), a.y);
    m.press(a, Modifiers::default());
    m.move_to(out, Modifiers::default());
    m.release(out, Modifiers::default());
    assert_eq!(
        m.doc().selection.iter().copied().collect::<Vec<_>>(),
        [k(30, 6)]
    );
    assert_eq!(m.names().last().map(String::as_str), Some("select"));
    // Released: a later move with the button up outside starts nothing.
    let names = m.names().len();
    m.vcx.simulate_mouse_move(out, None, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(m.names().len(), names);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_transform_box_snaps_scaled_keys_to_frames(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.update(|_, cx| {
        m.store
            .dispatch(SetDopeSelection(vec![k(10, 1), k(10, 2), k(10, 3)]), cx)
    });
    m.vcx.run_until_parked();
    // Keys at 0, 1, 2; the right side from 2 to 2.5 is a factor of 1.25: key 2 would land
    // on 1.25, between frames (10 per second), and snaps to 1.3.
    let (a, b) = (m.at(2.0, 0, 10.), m.at(2.5, 0, 10.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    assert_eq!(m.shown(0), [0.0, 1.3, 2.5], "the preview snaps too");
    m.release(b, Modifiers::default());
    assert_eq!(m.times(10), [0.0, 1.3, 2.5]);
    // Out past the window's edge, released there: still one snapped scale.
    let a = m.at(2.5, 0, 10.);
    let out = point(m.body().right() + px(80.), a.y);
    m.press(a, Modifiers::default());
    m.move_to(out, Modifiers::default());
    m.release(out, Modifiers::default());
    let times = m.times(10);
    assert!(times[2] > 3.5, "{times:?}");
    assert!(
        times
            .iter()
            .all(|t| ((t * 10.).round() - t * 10.).abs() < 1e-9),
        "on frames: {times:?}"
    );
    assert_eq!(m.names(), ["scale_keys", "scale_keys"]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_cancelled_drag_restores_the_keys_and_commits_nothing(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.update(|_, cx| {
        m.store
            .dispatch(SetDopeSelection(vec![k(10, 1), k(10, 3)]), cx)
    });
    m.vcx.run_until_parked();
    let names = m.names().len();
    let selection = m.doc().selection.clone();
    // A transform-box scale, cancelled by the host mid-drag.
    let (a, b) = (m.at(2.0, 0, 10.), m.at(3.0, 0, 10.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    assert_eq!(m.shown(0), [0.0, 1.0, 3.0], "the keys preview the scale");
    assert!(m.update(|s, cx| s.cancel_drag(cx)));
    assert_eq!(m.shown(0), [0.0, 1.0, 2.0], "the preview is gone");
    m.release(b, Modifiers::default());
    assert_eq!(m.times(10), [0.0, 1.0, 2.0], "nothing committed");
    assert_eq!(m.names().len(), names, "no action ran");
    assert_eq!(m.doc().selection, selection, "the selection stayed");
    assert!(
        !m.update(|s, cx| s.cancel_drag(cx)),
        "nothing left to cancel"
    );

    // A box selection, cancelled with Escape.
    m.vcx.update(|window, cx| {
        let focus = guiraffe_gpui::Focusable::focus_handle(m.sheet.read(cx), cx);
        window.focus(&focus, cx);
    });
    let (a, b) = (m.at(0.6, 0, 0.), m.at(1.2, 0, 0.));
    m.press(a, Modifiers::default());
    m.move_to(b, Modifiers::default());
    assert!(m.vcx.update(|_, cx| m.sheet.read(cx).is_dragging()));
    m.vcx.simulate_keystrokes("escape");
    m.vcx.run_until_parked();
    assert!(!m.vcx.update(|_, cx| m.sheet.read(cx).is_dragging()));
    m.release(b, Modifiers::default());
    assert_eq!(m.names().len(), names, "the box selected nothing");
    assert_eq!(m.doc().selection, selection);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn click_selects_one_ctrl_toggles_and_shift_extends_from_the_anchor(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let selected = |m: &mut Mounted<'_>| {
        let mut keys = m.vcx.update(|_, cx| m.sheet.read(cx).selected_keys(cx));
        keys.sort();
        keys
    };
    let p = m.at(1.0, 0, 0.);
    m.click(p, Modifiers::default());
    assert_eq!(selected(&mut m), [k(10, 2)]);
    // Rows 0..=1, times 1..=1.5.
    let p = m.at(1.5, 1, 0.);
    m.click(p, shift());
    assert_eq!(selected(&mut m), [k(10, 2), k(20, 5)]);
    // The anchor stays: now times 0.5..=1.
    let p = m.at(0.5, 1, 0.);
    m.click(p, shift());
    assert_eq!(selected(&mut m), [k(10, 2), k(20, 4)]);
    let p = m.at(2.0, 0, 0.);
    m.click(p, ctrl);
    assert_eq!(selected(&mut m), [k(10, 2), k(10, 3), k(20, 4)]);
    m.click(p, ctrl);
    assert_eq!(selected(&mut m), [k(10, 2), k(20, 4)]);
    // Ctrl-click moved the anchor to key 3 (t 2): Shift-click row 2's key at 3.
    let p = m.at(3.0, 2, 0.);
    m.click(p, shift());
    assert_eq!(selected(&mut m), [k(10, 3), k(30, 6)]);
    let p = m.at(0.0, 0, 0.);
    m.click(p, Modifiers::default());
    assert_eq!(selected(&mut m), [k(10, 1)]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_host_sets_the_row_scroll_clamped_to_the_rows(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.vcx.simulate_resize(size(px(1000.), px(80.)));
    m.vcx.run_until_parked();
    let offset = m.update(|s, cx| {
        s.set_offset(10., cx);
        s.offset()
    });
    assert_eq!(offset, 10.);
    let max = m.update(|s, cx| {
        s.set_offset(1e9, cx);
        s.offset()
    });
    assert!(max > 10. && max < 1e9, "clamped: {max}");
    let top = m.update(|s, cx| {
        s.set_offset(-5., cx);
        s.offset()
    });
    assert_eq!(top, 0.);
}
