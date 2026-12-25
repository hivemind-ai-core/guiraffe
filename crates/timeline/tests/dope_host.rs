//! `DopeSheet` host orientation (#192): the time view, playhead follow, row focus, ruler
//! scrubbing and time bounds.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::{
    apply,
    protocol::{ActionBus, Source},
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
        ChannelId, DopeAction, DopeChannel, DopeDoc, DopeEvent, DopeKey, DopeSheet, KeyRef, ROW_H,
        RULER_H, ValueBounds, dope_store,
    },
    dope_store::SetPlayhead,
};

struct Root(Entity<DopeSheet>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// A value channel (10) with keys at 0, 1 and 2, then a collapsed group (100) of 30 marker
/// channels (101..=130), each with one key at 0.5.
fn doc() -> DopeDoc {
    let mut channels = vec![
        DopeChannel::value(
            10,
            "Cutoff",
            vec![
                DopeKey::new(1, 0.0, 0.0, Interp::Linear),
                DopeKey::new(2, 1.0, 10.0, Interp::Linear),
                DopeKey::new(3, 2.0, 4.0, Interp::Linear),
            ],
            ValueBounds::new(0.0, 10.0),
        ),
        DopeChannel::group(100, "Lanes"),
    ];
    for i in 1..=30u64 {
        channels.push(
            DopeChannel::keys(
                100 + i,
                format!("Lane {i}"),
                vec![DopeKey::new(100 + i, 0.5, 0.0, Interp::Linear)],
            )
            .with_parent(100),
        );
    }
    let mut doc = DopeDoc::new(channels);
    doc.apply(DopeAction::SetChannelFlag {
        channel: ChannelId(100),
        flag: guiraffe_timeline::dope_sheet::ChannelFlag::Collapsed,
        on: true,
    });
    doc
}

struct Mounted<'a> {
    sheet: Entity<DopeSheet>,
    store: Store<DopeDoc>,
    events: Rc<RefCell<Vec<DopeEvent>>>,
    actions: Rc<RefCell<Vec<(Source, String)>>>,
    vcx: &'a mut VisualTestContext,
}

struct Recorder(Rc<RefCell<Vec<(Source, String)>>>);
impl guiraffe_core::protocol::Interceptor for Recorder {
    fn before(
        &self,
        _: guiraffe_core::protocol::ControlId,
        a: &guiraffe_core::protocol::Action,
        s: Source,
        _: &Window,
        _: &guiraffe_gpui::App,
    ) -> Result<(), guiraffe_core::protocol::ActionError> {
        self.0.borrow_mut().push((s, a.name.to_string()));
        Ok(())
    }
    fn after(
        &self,
        _: guiraffe_core::protocol::ControlId,
        _: &guiraffe_core::protocol::Action,
        _: Source,
        _: &Result<guiraffe_core::protocol::Outcome, guiraffe_core::protocol::ActionError>,
        _: &Window,
        _: &guiraffe_gpui::App,
    ) {
    }
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let actions = Rc::new(RefCell::new(Vec::new()));
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = dope_store(doc(), 50, cx);
        let sheet = DopeSheet::with_store(store.clone(), TimeFormat::Frames(10.), 8.0, cx);
        DopeSheet::register(&sheet, "automation", window, cx);
        ActionBus::add_interceptor(Rc::new(Recorder(actions.clone())), window, cx);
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
        events,
        actions,
        vcx,
    }
}

impl Mounted<'_> {
    fn body(&mut self) -> Bounds<Pixels> {
        self.vcx.debug_bounds("dope-body").expect("dope body")
    }
    fn view(&mut self) -> (f64, f64) {
        self.vcx.update(|_, cx| {
            let axis = *self.sheet.read(cx).axis();
            (axis.start, axis.end())
        })
    }
    fn doc(&mut self) -> DopeDoc {
        self.vcx
            .update(|_, cx| self.store.state(cx).as_ref().clone())
    }
    fn update(&mut self, f: impl FnOnce(&mut DopeSheet, &mut Context<DopeSheet>)) {
        self.vcx.update(|_, cx| self.sheet.update(cx, f));
        self.vcx.run_until_parked();
    }
    /// Window point at time `t` on the ruler.
    fn ruler(&mut self, t: f64) -> Point<Pixels> {
        let body = self.body();
        let x = self.vcx.update(|_, cx| self.sheet.read(cx).axis().x(t));
        body.origin + point(px(x as f32), px(-RULER_H / 2.))
    }
    /// Window point at time `t` in display row `row` (scroll applied).
    fn at(&mut self, t: f64, row: usize) -> Point<Pixels> {
        let body = self.body();
        let (x, offset) = self.vcx.update(|_, cx| {
            let s = self.sheet.read(cx);
            (s.axis().x(t), s.offset())
        });
        let y = row as f64 * f64::from(ROW_H) + f64::from(ROW_H) / 2. - offset;
        body.origin + point(px(x as f32), px(y as f32))
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_host_sets_the_view_and_follow_pages_with_the_playhead(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.update(|s, cx| s.set_view(10., 20., cx));
    let (start, end) = m.view();
    assert!(close(start, 10.) && close(end, 20.), "{start}..{end}");
    // A time in view doesn't move it; one outside is centred.
    m.update(|s, cx| s.scroll_to_time(12., cx));
    assert!(close(m.view().0, 10.));
    m.update(|s, cx| s.scroll_to_time(40., cx));
    let (start, end) = m.view();
    assert!(close(start, 35.) && close(end, 45.), "{start}..{end}");
    // Follow: the transport moves past the right edge, the view pages to it.
    m.vcx.update(|_, cx| m.store.dispatch(SetPlayhead(44.), cx));
    m.vcx.run_until_parked();
    m.update(|s, cx| s.set_follow_playhead(true, cx));
    assert!(close(m.view().0, 35.), "in view: no page");
    m.vcx.update(|_, cx| m.store.dispatch(SetPlayhead(46.), cx));
    m.vcx.run_until_parked();
    assert!(close(m.view().0, 46.), "paged: {:?}", m.view());
    // The user may pan away while the playhead stands still.
    m.update(|s, cx| s.set_view(0., 10., cx));
    assert!(close(m.view().0, 0.));
    assert!(m.events.borrow().is_empty(), "view changes are not edits");
    assert!(m.actions.borrow().is_empty());
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn focus_channel_expands_scrolls_moves_the_cursor_and_focuses(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    assert!(!m.update_ret(|s, cx| s.focus_channel(ChannelId(999), cx)));
    assert!(m.update_ret(|s, cx| s.focus_channel(ChannelId(128), cx)));
    let doc = m.doc();
    assert!(
        doc.channel(ChannelId(100)).is_some_and(|g| !g.collapsed),
        "its group opened"
    );
    // Rows: Cutoff, Lanes, Lane 1.. so Lane 28 is row 29.
    let (cursor, offset, focused) = m.vcx.update(|window, cx| {
        let s = m.sheet.read(cx);
        (
            s.cursor_row(),
            s.offset(),
            guiraffe_gpui::Focusable::focus_handle(s, cx).is_focused(window),
        )
    });
    assert_eq!(cursor, 29);
    let height = f64::from(f32::from(m.body().size.height));
    let (top, bottom) = (29. * f64::from(ROW_H), 30. * f64::from(ROW_H));
    assert!(
        offset <= top && bottom <= offset + height + 1e-6,
        "row {top}..{bottom} shows in {offset}+{height}"
    );
    assert!(focused, "the sheet has keyboard focus");
    assert!(m.events.borrow().is_empty(), "a host request, not an edit");
    // The keyboard now acts on that row: K inserts at the playhead (0).
    m.vcx.simulate_keystrokes("k");
    assert!(
        m.doc()
            .channel(ChannelId(128))
            .is_some_and(|c| c.curve.at_time(0.0).is_some())
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_ruler_drag_scrubs_until_release(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let (a, b) = (m.ruler(1.0), m.ruler(2.0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    m.vcx.run_until_parked();
    let mid = m.ruler(1.5);
    m.vcx
        .simulate_mouse_move(mid, Some(MouseButton::Left), Modifiers::default());
    m.vcx.run_until_parked();
    assert!(close(m.doc().playhead, 1.5), "{}", m.doc().playhead);
    // Below the ruler, over the keys, the drag still scrubs.
    let below = point(b.x, b.y + px(RULER_H + ROW_H * 2.));
    m.vcx
        .simulate_mouse_move(below, Some(MouseButton::Left), Modifiers::default());
    m.vcx.run_until_parked();
    assert!(close(m.doc().playhead, 2.0), "{}", m.doc().playhead);
    m.vcx
        .simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
    m.vcx.run_until_parked();
    let seeks = m
        .events
        .borrow()
        .iter()
        .filter(|e| matches!(e, DopeEvent::Seek(_)))
        .count();
    assert_eq!(seeks, 3, "press, then one per new time");
    assert!(
        m.actions
            .borrow()
            .iter()
            .all(|(s, n)| *s == Source::Pointer && n == "seek")
    );
    // Released: a body drag no longer seeks.
    let (p, q) = (m.at(0.2, 0), m.at(0.6, 0));
    m.vcx
        .simulate_mouse_down(p, MouseButton::Left, Modifiers::default());
    m.vcx
        .simulate_mouse_move(q, Some(MouseButton::Left), Modifiers::default());
    m.vcx
        .simulate_mouse_up(q, MouseButton::Left, Modifiers::default());
    m.vcx.run_until_parked();
    assert!(close(m.doc().playhead, 2.0));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn time_bounds_hold_drags_and_inserts_inside_the_range(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.update(|s, cx| s.set_time_bounds(Some((0.5, 3.0)), cx));
    assert_eq!(
        m.vcx.update(|_, cx| m.sheet.read(cx).time_bounds(cx)),
        Some((0.5, 3.0))
    );
    // Drag key 3 (t 2) far right: the preview stops at the end, and so does the commit.
    let (a, b) = (m.at(2.0, 0), m.at(3.6, 0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    m.vcx
        .simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::default());
    m.vcx.run_until_parked();
    let preview = m.vcx.update(|_, cx| {
        m.sheet
            .read(cx)
            .channels()
            .first()
            .map(|c| c.keys().to_vec())
            .unwrap_or_default()
    });
    assert_eq!(preview, [0.0, 1.0, 3.0], "the preview is clamped");
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
    m.vcx.run_until_parked();
    assert_eq!(m.doc().key(KeyRef::new(10, 3)).map(|k| k.key.t), Some(3.0));
    // Inserting past the end lands on the end.
    m.update(|s, cx| {
        s.perform(
            DopeAction::InsertKey {
                channel: ChannelId(10),
                t: 7.0,
                value: None,
            },
            cx,
        )
        .ok();
    });
    assert!(
        m.doc()
            .channel(ChannelId(10))
            .is_some_and(|c| c.curve.keys().len() == 3),
        "3.0 is taken: refused"
    );
    m.update(|s, cx| {
        s.perform(
            DopeAction::InsertKey {
                channel: ChannelId(10),
                t: 0.1,
                value: None,
            },
            cx,
        )
        .ok();
    });
    assert!(
        m.doc()
            .channel(ChannelId(10))
            .is_some_and(|c| c.curve.at_time(0.5).is_some()),
        "clamped to the start"
    );
}

impl Mounted<'_> {
    fn update_ret<R>(&mut self, f: impl FnOnce(&mut DopeSheet, &mut Context<DopeSheet>) -> R) -> R {
        let r = self.vcx.update(|_, cx| self.sheet.update(cx, f));
        self.vcx.run_until_parked();
        r
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_time_scrollbar_pans_and_zooms_and_reports_the_view(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.update(|s, cx| {
        s.set_time_scrollbar(true, cx);
        s.set_row_scrollbar(true, cx);
        s.set_time_extent(Some((0., 100.)), cx);
    });
    // The row bar narrows the body; the view keeps its scale, so set it once laid out.
    m.update(|s, cx| s.set_view(10., 20., cx));
    let (start, end) = m.vcx.update(|_, cx| m.sheet.read(cx).visible_range());
    assert!(close(start, 10.) && close(end, 20.), "{start}..{end}");
    let bar = m.vcx.debug_bounds("dope-time-scrollbar").expect("time bar");
    let body = m.body();
    assert_eq!(bar.size.width, body.size.width);
    let axis_w = m.vcx.update(|_, cx| m.sheet.read(cx).axis().width);
    assert!(
        close(axis_w, f64::from(f32::from(body.size.width))),
        "the axis spans the narrowed body"
    );
    let track = f64::from(f32::from(bar.size.width));
    let x = |t: f64| bar.origin.x + px((t / 100. * track) as f32);
    let mid = bar.center().y;
    // The start edge dragged left zooms out; the end stays.
    let edge = x(10.) + px(2.);
    m.vcx
        .simulate_mouse_down(point(edge, mid), MouseButton::Left, Modifiers::default());
    m.vcx.simulate_mouse_move(
        point(edge - px((5. / 100. * track) as f32), mid),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    m.vcx.simulate_mouse_up(
        point(edge - px((5. / 100. * track) as f32), mid),
        MouseButton::Left,
        Modifiers::default(),
    );
    m.vcx.run_until_parked();
    let (start, end) = m.view();
    assert!(
        (start - 5.).abs() < 0.2 && close(end, 20.),
        "{start}..{end}"
    );
    assert!(matches!(
        m.events.borrow().last(),
        Some(DopeEvent::ViewChanged {
            source: Source::Pointer,
            ..
        })
    ));
    // A press after the thumb pages forward one view.
    m.vcx
        .simulate_click(point(x(90.), mid), Modifiers::default());
    m.vcx.run_until_parked();
    let (s2, e2) = m.view();
    assert!(close(s2, end) && close(e2 - s2, end - start), "{s2}..{e2}");
    assert!(m.actions.borrow().is_empty(), "navigation is not an edit");
    assert!(m.vcx.debug_bounds("dope-row-scrollbar").is_some());
}

/// Paints value keys as its own shape (a bar) and leaves the others to the sheet.
struct Bars(Rc<RefCell<Vec<(ChannelId, f64, bool)>>>);
impl guiraffe_timeline::DopeKeyPainter for Bars {
    fn paint(
        &self,
        key: &guiraffe_timeline::DopeKeyPaint,
        window: &mut Window,
        _: &guiraffe_gpui::App,
    ) -> bool {
        self.0
            .borrow_mut()
            .push((key.channel, key.time, key.selected));
        if key.channel != ChannelId(10) {
            return false;
        }
        window.paint_quad(guiraffe_gpui::fill(
            Bounds::new(
                key.center - point(px(1.), key.radius),
                size(px(2.), key.radius * 2.),
            ),
            key.ink,
        ));
        true
    }
}

struct Strips(Rc<RefCell<Vec<(ChannelId, bool, Pixels)>>>);
impl guiraffe_timeline::DopeRowPainter for Strips {
    fn paint(
        &self,
        row: &guiraffe_timeline::DopeRowPaint<'_>,
        _: &mut Window,
        _: &guiraffe_gpui::App,
    ) {
        self.0
            .borrow_mut()
            .push((row.channel, row.summary, row.bounds.size.height));
    }
}

#[guiraffe_gpui::test]
fn key_and_row_painters_see_each_visible_key_and_row(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let keys = Rc::new(RefCell::new(Vec::new()));
    let rows = Rc::new(RefCell::new(Vec::new()));
    let (k, r) = (keys.clone(), rows.clone());
    m.update(move |s, cx| {
        s.set_key_painter(Some(Rc::new(Bars(k))), cx);
        s.set_row_painter(Some(Rc::new(Strips(r))), cx);
    });
    let painted: Vec<_> = keys.borrow().iter().map(|k| (k.0, k.1)).collect();
    for t in [0.0, 1.0, 2.0] {
        assert!(painted.contains(&(ChannelId(10), t)), "{painted:?}");
    }
    // The collapsed group's summary key.
    assert!(painted.iter().any(|k| k.0 == ChannelId(100)), "{painted:?}");
    {
        let rows = rows.borrow();
        assert!(
            rows.iter().any(|r| r.0 == ChannelId(10) && !r.1),
            "{rows:?}"
        );
        assert!(rows.iter().any(|r| r.0 == ChannelId(100)), "{rows:?}");
        assert!(rows.iter().all(|r| r.2 == px(ROW_H)));
    }
    // Clearing the painter restores the sheet's own shapes.
    keys.borrow_mut().clear();
    m.update(|s, cx| s.set_key_painter(None, cx));
    assert!(keys.borrow().is_empty());
}
