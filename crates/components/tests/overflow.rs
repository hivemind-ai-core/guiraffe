//! Overflow rows (issue 19): tabs that don't fit move into a "…" menu, the selected and
//! focused tabs are swapped in, the menu and the bus select hidden tabs, vertical strips
//! overflow the same way, a toolbar row's hidden buttons stay on the bus; goldens of a
//! clipped row in both themes.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::{
    Strip, StripItem,
    button::Button,
    overflow::more_button_id,
    segmented::{
        SegmentId as TabId, SegmentedAction, SegmentedControl as Tabs, SegmentedDoc as TabsDoc,
        SegmentedEvent, SegmentedItem as TabItem, SegmentedStyle, SetSelected,
        segmented_store as tabs_store, tab_element_id, tabs_more_id,
    },
};
use guiraffe_core::{
    GuiraffeTheme, Scheme, apply,
    protocol::{ActionBus, ControlId, Source},
};
use guiraffe_gpui::{
    AppContext, Context, ElementId, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size, test::TestWindowExt,
};
use guiraffe_state::Store;
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// The events as these tests compare them: the source only where it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabsEvent {
    Selected(TabId),
    Closed { id: TabId, selected: Option<TabId> },
    Reselected { id: TabId, source: Source },
}

impl From<&SegmentedEvent> for TabsEvent {
    fn from(e: &SegmentedEvent) -> Self {
        match *e {
            SegmentedEvent::Selected { id, .. } => Self::Selected(id),
            SegmentedEvent::Closed { id, selected, .. } => Self::Closed { id, selected },
            SegmentedEvent::Reselected { id, source } => Self::Reselected { id, source },
            _ => panic!("unexpected event {e:?}"),
        }
    }
}

struct Root {
    tabs: Entity<Tabs>,
    height: Option<f32>,
}
impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(12.))
            .flex()
            .flex_col()
            .items_start()
            .child(match self.height {
                // A vertical strip in a panel of fixed height.
                Some(h) => div()
                    .h(px(h))
                    .flex()
                    .child(self.tabs.clone())
                    .into_any_element(),
                None => div().w_full().child(self.tabs.clone()).into_any_element(),
            })
    }
}

fn doc() -> TabsDoc {
    TabsDoc::new(vec![
        TabItem::keyed(1, "Rhythm"),
        TabItem::keyed(2, "Melody"),
        TabItem::keyed(3, "Counterpoint"),
        TabItem::keyed(4, "Drums"),
        TabItem::keyed(5, "Chords"),
    ])
}

struct Mounted<'a> {
    tabs: Entity<Tabs>,
    store: Store<TabsDoc>,
    id: ControlId,
    events: Rc<RefCell<Vec<TabsEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(
    cx: &mut TestAppContext,
    options: SegmentedStyle,
    height: Option<f32>,
    width: f32,
) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let events = Rc::new(RefCell::new(Vec::new()));
    let ev = events.clone();
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = tabs_store(doc(), cx);
        let tabs = Tabs::with_store(store.clone(), options, cx);
        let id = Tabs::register(&tabs, "patterns/tabs", window, cx);
        cx.subscribe(&tabs, move |_, _, e: &SegmentedEvent, _| {
            ev.borrow_mut().push(e.into())
        })
        .detach();
        parts = Some((tabs.clone(), store, id));
        Root { tabs, height }
    });
    vcx.simulate_resize(size(px(width), px(300.)));
    vcx.run_until_parked();
    let (tabs, store, id) = parts.unwrap_or_else(|| panic!("mounted"));
    let m = Mounted {
        tabs,
        store,
        id,
        events,
        vcx,
    };
    frame(m.vcx);
    m
}

fn frame(vcx: &mut VisualTestContext) {
    vcx.update(|w, cx| w.render_frame(cx));
    vcx.run_until_parked();
}

fn shown(vcx: &mut VisualTestContext, ids: &[u64]) -> Vec<u64> {
    vcx.update(|w, _| {
        ids.iter()
            .copied()
            .filter(|id| w.try_find(tab_element_id(TabId(*id))).is_some())
            .collect()
    })
}

fn overflowed(m: &mut Mounted<'_>) -> Vec<u64> {
    let tabs = m.tabs.clone();
    m.vcx
        .update(|_, cx| tabs.read(cx).overflowed(cx))
        .into_iter()
        .map(|t| t.0)
        .collect()
}

const ALL: [u64; 5] = [1, 2, 3, 4, 5];

#[guiraffe_gpui::test]
fn resizing_moves_tabs_in_and_out_without_rerendering_the_row(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedStyle::TABS, None, 800.);
    assert_eq!(overflowed(&mut m), Vec::<u64>::new());
    assert_eq!(shown(m.vcx, &ALL), ALL);
    assert!(
        m.vcx.update(|w, _| w.try_find(tabs_more_id()).is_none()),
        "no button when all fit"
    );

    let notified = Rc::new(std::cell::Cell::new(0));
    let count = notified.clone();
    let tabs = m.tabs.clone();
    m.vcx.update(|_, cx| {
        cx.observe(&tabs, move |_, _| count.set(count.get() + 1))
            .detach()
    });

    // "Rhythm · Melody · Counterpoint · Drums · Chords" in 260 px: the row breaks
    // before the first tab that doesn't fully fit; nothing is half-visible.
    m.vcx.simulate_resize(size(px(260.), px(300.)));
    frame(m.vcx);
    let hidden = overflowed(&mut m);
    assert!(!hidden.is_empty(), "something overflows at 260 px");
    let visible = shown(m.vcx, &ALL);
    assert_eq!(visible.len() + hidden.len(), 5);
    assert_eq!(visible, ALL[..visible.len()], "a leading run stays");
    let row_right = m.vcx.update(|w, _| w.find("tabs").bounds().right());
    for id in &visible {
        let b = m
            .vcx
            .update(|w, _| w.find(tab_element_id(TabId(*id))).bounds());
        assert!(b.right() <= row_right, "tab {id} is fully inside the row");
    }
    let more = m.vcx.update(|w, _| w.find(tabs_more_id()).bounds());
    assert!(more.right() <= row_right + px(0.5), "the … button fits");

    m.vcx.simulate_resize(size(px(800.), px(300.)));
    frame(m.vcx);
    assert_eq!(overflowed(&mut m), Vec::<u64>::new());
    assert_eq!(shown(m.vcx, &ALL), ALL);
    assert_eq!(notified.get(), 0, "a resize never notifies the tab row");
    assert!(m.events.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn the_selected_tab_is_swapped_into_the_row(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedStyle::TABS, None, 260.);
    let hidden = overflowed(&mut m);
    assert!(hidden.contains(&5));
    let store = m.store.clone();
    m.vcx
        .update(|_, cx| store.dispatch(SetSelected(Some(TabId(5))), cx));
    m.vcx.run_until_parked();
    frame(m.vcx);
    assert!(!overflowed(&mut m).contains(&5), "selected: visible");
    let visible = shown(m.vcx, &ALL);
    assert_eq!(visible.last(), Some(&5), "after the leading run");
    let gap = m.vcx.update(|w, _| {
        let before = w
            .find(tab_element_id(TabId(visible[visible.len() - 2])))
            .bounds();
        let pinned = w.find(tab_element_id(TabId(5))).bounds();
        f32::from(pinned.left() - before.right())
    });
    assert!(
        gap.abs() < 0.5,
        "placed right after the last visible tab, got {gap}"
    );
}

#[guiraffe_gpui::test]
fn the_menu_selects_a_hidden_tab(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedStyle::TABS, None, 260.);
    let hidden = overflowed(&mut m);
    let first = hidden[0];
    m.vcx.update(|w, cx| w.click(tabs_more_id(), cx));
    m.vcx.run_until_parked();
    frame(m.vcx);
    // The menu lists the hidden tabs in order; item 0 is the first.
    m.vcx.update(|w, cx| w.click(ElementId::Integer(0), cx));
    m.vcx.run_until_parked();
    assert_eq!(*m.events.borrow(), [TabsEvent::Selected(TabId(first))]);
    frame(m.vcx);
    assert!(
        !overflowed(&mut m).contains(&first),
        "now selected, so shown"
    );
}

#[guiraffe_gpui::test]
fn a_hidden_tab_is_driven_over_the_bus(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedStyle::TABS, None, 260.);
    assert!(overflowed(&mut m).contains(&5));
    let id = m.id;
    m.vcx
        .update(|window, cx| {
            ActionBus::dispatch_in(
                id,
                &SegmentedAction::select(5).to_action(),
                Source::Script,
                window,
                cx,
            )
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(*m.events.borrow(), [TabsEvent::Selected(TabId(5))]);
}

#[guiraffe_gpui::test]
fn arrowing_past_the_last_visible_tab_brings_the_next_one_in(cx: &mut TestAppContext) {
    let m = mount(cx, SegmentedStyle::TABS, None, 260.);
    let tabs = m.tabs.clone();
    m.vcx
        .update(|window, cx| tabs.read(cx).focus_handle(cx).focus(window, cx));
    m.vcx.simulate_keystrokes("end");
    frame(m.vcx);
    assert!(
        shown(m.vcx, &ALL).contains(&5),
        "the focused tab is swapped in"
    );
    assert!(shown(m.vcx, &ALL).contains(&1), "the selected tab stays");
    m.vcx.simulate_keystrokes("enter");
    assert_eq!(*m.events.borrow(), [TabsEvent::Selected(TabId(5))]);
}

#[guiraffe_gpui::test]
fn a_vertical_strip_overflows_into_the_menu_too(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedStyle::TABS_VERTICAL, Some(110.), 400.);
    let hidden = overflowed(&mut m);
    assert!(!hidden.is_empty(), "five 32 px tabs don't fit 110 px");
    let visible = shown(m.vcx, &ALL);
    assert_eq!(visible, ALL[..visible.len()]);
    let (strip, more) = m
        .vcx
        .update(|w, _| (w.find("tabs").bounds(), w.find(tabs_more_id()).bounds()));
    assert!(
        more.bottom() <= strip.bottom() + px(0.5),
        "the … button is inside the strip"
    );
    m.vcx.update(|w, cx| w.click(tabs_more_id(), cx));
    m.vcx.run_until_parked();
    frame(m.vcx);
    m.vcx.update(|w, cx| w.click(ElementId::Integer(0), cx));
    m.vcx.run_until_parked();
    assert_eq!(*m.events.borrow(), [TabsEvent::Selected(TabId(hidden[0]))]);
}

#[guiraffe_gpui::test]
fn overflow_off_shows_no_button(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        SegmentedStyle {
            overflow: guiraffe_components::SegmentedOverflow::Clip,
            ..SegmentedStyle::TABS
        },
        None,
        260.,
    );
    assert_eq!(overflowed(&mut m), Vec::<u64>::new());
    assert!(m.vcx.update(|w, _| w.try_find(tabs_more_id()).is_none()));
}

// --- Toolbar row ---------------------------------------------------------------

const TOOLS: [&str; 6] = ["Pencil", "Erase", "Select", "Split", "Glue", "Mute"];

/// The first five tools are bus controls; the last uses a callback.
struct Bar {
    activated: Rc<RefCell<Vec<(&'static str, Source)>>>,
    log: Rc<RefCell<Vec<&'static str>>>,
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<StripItem> = TOOLS
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                let path = format!("piano/{}", label.to_lowercase());
                let activated = self.activated.clone();
                let button = Button::new(path.clone())
                    .label(label)
                    .path(path.clone())
                    .on_activate(move |source, _, _| activated.borrow_mut().push((label, source)));
                let item = StripItem::new(label, button);
                if i < 5 {
                    // The first layout interns the path. Subsequent layouts have the id.
                    if let Some(id) = ControlId::lookup(&path, cx) {
                        item.control(id)
                    } else {
                        item.on_activate(move |source, w, cx| {
                            let id = ControlId::lookup(&path, cx).expect("laid out");
                            ActionBus::dispatch_in(
                                id,
                                &guiraffe_core::protocol::Action {
                                    name: "activate".into(),
                                    payload: guiraffe_core::widget_value::Value::Null,
                                },
                                source,
                                w,
                                cx,
                            )
                            .expect("mounted");
                        })
                    }
                } else {
                    let log = self.log.clone();
                    item.on_activate(move |_, _, _| log.borrow_mut().push(label))
                }
            })
            .collect();
        div()
            .size_full()
            .p(px(8.))
            .child(Strip::new("piano-toolbar").overflow(true).items(items))
    }
}

#[guiraffe_gpui::test]
fn a_toolbar_row_hides_buttons_that_stay_on_the_bus(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let log = Rc::new(RefCell::new(Vec::new()));
    let activated = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let a = activated.clone();
    let (_, vcx) = cx.add_window_view(|_, _| Bar {
        activated: a,
        log: l,
    });
    vcx.simulate_resize(size(px(220.), px(120.)));
    vcx.run_until_parked();
    frame(vcx);
    let more = more_button_id("piano-toolbar");
    assert!(
        vcx.update(|w, _| w.try_find(more.clone()).is_some()),
        "six buttons overflow 220 px"
    );
    // The last button is hidden but still registered: a script activates it.
    let mute = vcx.update(|_, cx| ControlId::lookup("piano/mute", cx).expect("registered"));
    vcx.update(|w, cx| {
        assert!(ActionBus::describe_in(mute, w, cx).is_ok());
        ActionBus::dispatch_in(
            mute,
            &guiraffe_core::protocol::Action {
                name: "activate".into(),
                payload: guiraffe_core::widget_value::Value::Null,
            },
            Source::Script,
            w,
            cx,
        )
        .ok();
    });
    assert_eq!(*activated.borrow(), [("Mute", Source::Script)]);
    activated.borrow_mut().clear();
    // The menu activates a hidden control over the bus, tagged as a pointer input.
    let first_hidden = (0..6)
        .find(|i| {
            vcx.update(|w, _| {
                w.try_find(ElementId::Name(
                    format!("piano/{}", TOOLS[*i].to_lowercase()).into(),
                ))
                .is_none()
            })
        })
        .unwrap_or_else(|| panic!("a hidden tool"));
    vcx.update(|w, cx| w.click(more, cx));
    vcx.run_until_parked();
    frame(vcx);
    vcx.update(|w, cx| w.click(ElementId::Integer(0), cx));
    vcx.run_until_parked();
    if first_hidden < 5 {
        assert_eq!(
            *activated.borrow(),
            [(TOOLS[first_hidden], Source::Pointer)]
        );
    } else {
        assert_eq!(*log.borrow(), ["Mute"]);
    }
}

// --- Goldens ---------------------------------------------------------------------

#[test]
fn clipped_tab_rows_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(300.), px(80.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                // Chords is selected, so it is swapped in after the leading run.
                let store = tabs_store(doc(), cx);
                store.dispatch_now(SetSelected(Some(TabId(5))), cx);
                let tabs = Tabs::with_store(store, SegmentedStyle::TABS, cx);
                cx.new(|_| Root { tabs, height: None })
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "tabs-overflow-light"
        } else {
            "tabs-overflow-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
