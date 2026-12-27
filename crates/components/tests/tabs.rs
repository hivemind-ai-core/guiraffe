//! Tabs: click, keyboard and bus give the same events; closing moves the selection
//! predictably; host writes don't echo; goldens in both themes.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::{
    Orientation, SegmentedLook,
    segmented::{
        SegmentId as TabId, SegmentedAction, SegmentedControl as Tabs, SegmentedDoc as TabsDoc,
        SegmentedEvent, SegmentedItem as TabItem, SegmentedStyle, SetItems as SetTabs, SetSelected,
        segmented_store as tabs_store, tab_close_id, tab_element_id,
    },
};
use guiraffe_core::{
    GuiraffeTheme, Scheme, Size, apply,
    protocol::{ActionBus, ControlId, Source},
};
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size, test::TestWindowExt,
};
use guiraffe_icons::IconName;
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

struct Root(Entity<Tabs>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(12.))
            .child(self.0.clone())
    }
}

fn doc() -> TabsDoc {
    TabsDoc::new(vec![
        TabItem::keyed(1, "Mixer").icon(IconName::Settings),
        TabItem::keyed(2, "Piano roll").closable(),
        TabItem::keyed(3, "Browser")
            .icon(IconName::Folder)
            .badge("12")
            .closable(),
        TabItem::keyed(4, "Locked").disabled(true),
        TabItem::keyed(5, "Notes").closable(),
    ])
}

struct Mounted<'a> {
    tabs: Entity<Tabs>,
    store: Store<TabsDoc>,
    id: ControlId,
    events: Rc<RefCell<Vec<TabsEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    mount_with(cx, SegmentedStyle::TABS)
}

fn mount_with(cx: &mut TestAppContext, options: SegmentedStyle) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let events = Rc::new(RefCell::new(Vec::new()));
    let ev = events.clone();
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = tabs_store(doc(), cx);
        let tabs = Tabs::with_store(store.clone(), options, cx);
        let id = Tabs::register(&tabs, "editor/tabs", window, cx);
        cx.subscribe(&tabs, move |_, _, e: &SegmentedEvent, _| {
            ev.borrow_mut().push(e.into())
        })
        .detach();
        parts = Some((tabs.clone(), store, id));
        Root(tabs)
    });
    vcx.simulate_resize(size(px(800.), px(200.)));
    vcx.run_until_parked();
    let (tabs, store, id) = parts.expect("mounted");
    Mounted {
        tabs,
        store,
        id,
        events,
        vcx,
    }
}

#[guiraffe_gpui::test]
fn click_key_and_bus_select_alike(cx: &mut TestAppContext) {
    // Every size and variant behaves the same: the look never changes the keyboard or the bus.
    for options in [
        SegmentedStyle::TABS,
        SegmentedStyle {
            size: Some(Size::Xs),
            look: SegmentedLook::Track,
            ..SegmentedStyle::TABS
        },
        SegmentedStyle {
            size: Some(Size::Md),
            ..SegmentedStyle::TABS
        },
    ] {
        let click = {
            let m = mount_with(cx, options);
            m.vcx.update(|w, cx| w.click(tab_element_id(TabId(3)), cx));
            m.vcx.run_until_parked();
            m.events.take()
        };
        let key = {
            let m = mount_with(cx, options);
            m.vcx.update(|window, cx| {
                let handle = guiraffe_gpui::Focusable::focus_handle(m.tabs.read(cx), cx);
                handle.focus(window, cx);
            });
            m.vcx.simulate_keystrokes("right right enter");
            m.events.take()
        };
        let bus = {
            let m = mount_with(cx, options);
            m.vcx.update(|window, cx| {
                ActionBus::dispatch_in(
                    m.id,
                    &SegmentedAction::select(3).to_action(),
                    Source::Script,
                    window,
                    cx,
                )
                .ok();
            });
            m.events.take()
        };
        assert_eq!(click, [TabsEvent::Selected(TabId(3))]);
        assert_eq!(key, click, "arrows move focus, Enter selects");
        assert_eq!(bus, click);
    }
}

#[guiraffe_gpui::test]
fn size_and_variant_setters_restyle_without_events_or_redundant_notifies(cx: &mut TestAppContext) {
    let m = mount(cx);
    let notified = Rc::new(std::cell::Cell::new(0));
    let count = notified.clone();
    let tabs = m.tabs.clone();
    m.vcx.update(|_, cx| {
        cx.observe(&tabs, move |_, _| count.set(count.get() + 1))
            .detach();
    });
    let height = |vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| {
            w.render_frame(cx);
            f32::from(w.find(tab_element_id(TabId(1))).bounds().size.height)
        })
    };
    let sm = height(m.vcx);
    assert_eq!(sm, 32.);
    m.vcx.update(|_, cx| {
        tabs.update(cx, |t, cx| {
            t.update_style(|s| s.size = Some(Size::Sm), cx);
            t.update_style(|s| s.look = SegmentedLook::Underline, cx);
        })
    });
    assert_eq!(notified.get(), 0, "unchanged look: no notify");
    m.vcx.update(|_, cx| {
        tabs.update(cx, |t, cx| {
            t.update_style(|s| s.size = Some(Size::Xs), cx);
            t.update_style(|s| s.look = SegmentedLook::Track, cx);
        })
    });
    assert_eq!(
        notified.get(),
        1,
        "both changes in one update: one observer call"
    );
    assert_eq!(
        m.vcx
            .update(|_, cx| (tabs.read(cx).style().size, tabs.read(cx).style().look)),
        (Some(Size::Xs), SegmentedLook::Track)
    );
    m.vcx.run_until_parked();
    // Xs row (26 px) minus the pill track's inset on both sides.
    assert!(height(m.vcx) < sm);
    assert!(m.events.borrow().is_empty(), "host writes never echo");
}

#[guiraffe_gpui::test]
fn closing_moves_the_selection_predictably(cx: &mut TestAppContext) {
    let m = mount(cx);
    m.vcx
        .update(|_, cx| m.store.dispatch(SetSelected(Some(TabId(3))), cx));
    m.vcx.run_until_parked();
    m.vcx.update(|w, cx| w.click(tab_close_id(TabId(3)), cx));
    m.vcx.run_until_parked();
    let selected = m.vcx.update(|_, cx| m.tabs.read(cx).selected_id(cx));
    assert_eq!(
        selected,
        Some(TabId(5)),
        "the next enabled tab (4 is disabled)"
    );
    assert_eq!(
        *m.events.borrow(),
        [TabsEvent::Closed {
            id: TabId(3),
            selected: Some(TabId(5))
        }],
        "the close button doesn't also select its tab"
    );
    // Ctrl+W closes the focused closable tab.
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(m.tabs.read(cx), cx);
        handle.focus(window, cx);
    });
    m.vcx.simulate_keystrokes("ctrl-w");
    assert_eq!(
        m.vcx.update(|_, cx| m.tabs.read(cx).selected_id(cx)),
        Some(TabId(2))
    );
    assert_eq!(
        m.vcx.update(|_, cx| m.tabs.read(cx).doc(cx).items().len()),
        3
    );
}

#[guiraffe_gpui::test]
fn host_writes_never_echo(cx: &mut TestAppContext) {
    let m = mount(cx);
    m.vcx.update(|_, cx| {
        m.store.dispatch(SetSelected(Some(TabId(2))), cx);
        let mut tabs = m.store.state(cx).items().to_vec();
        tabs.reverse();
        tabs.push(TabItem::keyed(9, "New"));
        m.store.dispatch(SetTabs(tabs), cx);
    });
    m.vcx.run_until_parked();
    assert_eq!(
        m.vcx.update(|_, cx| m.tabs.read(cx).selected_id(cx)),
        Some(TabId(2))
    );
    assert!(m.events.borrow().is_empty());
    let _ = Modifiers::default();
}

#[test]
fn tabs_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(560.), px(80.)), move |window, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let store = tabs_store(doc(), cx);
                store.dispatch_now(SetSelected(Some(TabId(2))), cx);
                let tabs = Tabs::with_store(store, SegmentedStyle::TABS, cx);
                // Keyboard focus on the Browser tab, so the golden shows the focus ring.
                tabs.update(cx, |t, cx| t.focus_for_snapshot(TabId(3), window, cx));
                cx.new(|_| Root(tabs))
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "tabs-light"
        } else {
            "tabs-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

/// Every size (Xs, Sm, Md) in both variants, stacked, in both themes.
struct Gallery(Vec<Entity<Tabs>>);
impl Render for Gallery {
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
            .gap(px(10.))
            .children(self.0.iter().cloned())
    }
}

#[test]
fn tab_sizes_and_variants_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(640.), px(300.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let mut rows = Vec::new();
                for look in [SegmentedLook::Underline, SegmentedLook::Track] {
                    for size in [Size::Xs, Size::Sm, Size::Md] {
                        let store = tabs_store(doc(), cx);
                        store.dispatch_now(SetSelected(Some(TabId(2))), cx);
                        let options = SegmentedStyle {
                            size: Some(size),
                            look,
                            ..SegmentedStyle::TABS
                        };
                        rows.push(Tabs::with_store(store, options, cx));
                    }
                }
                cx.new(|_| Gallery(rows))
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "tabs-variants-light"
        } else {
            "tabs-variants-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[guiraffe_gpui::test]
fn vertical_strip_stacks_tabs_and_moves_with_up_and_down(cx: &mut TestAppContext) {
    let m = mount_with(
        cx,
        SegmentedStyle {
            strip_width: Some(64.),
            ..SegmentedStyle::TABS_VERTICAL
        },
    );
    let bounds = |vcx: &mut VisualTestContext, id: u64| {
        vcx.update(|w, cx| {
            w.render_frame(cx);
            w.find(tab_element_id(TabId(id))).bounds()
        })
    };
    let (first, second) = (bounds(m.vcx, 1), bounds(m.vcx, 2));
    assert!(second.origin.y > first.origin.y, "stacked top to bottom");
    assert_eq!(second.origin.x, first.origin.x);
    assert!(
        f32::from(first.size.width) <= 64.,
        "a long label ellipsizes inside the fixed strip"
    );
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(m.tabs.read(cx), cx);
        handle.focus(window, cx);
    });
    // Left/Right belong to the host in a strip; Down Down Enter selects the third tab.
    m.vcx.simulate_keystrokes("right down down enter");
    assert_eq!(*m.events.borrow(), [TabsEvent::Selected(TabId(3))]);
    m.vcx.simulate_keystrokes("up enter");
    assert_eq!(
        m.events.borrow().last().copied(),
        Some(TabsEvent::Selected(TabId(2)))
    );
    // The bus and the pointer select the same way.
    m.vcx.update(|w, cx| w.click(tab_element_id(TabId(5)), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.events.borrow().last().copied(),
        Some(TabsEvent::Selected(TabId(5)))
    );
    m.vcx.update(|window, cx| {
        ActionBus::dispatch_in(
            m.id,
            &SegmentedAction::select(1).to_action(),
            Source::Script,
            window,
            cx,
        )
        .ok();
    });
    assert_eq!(
        m.events.borrow().last().copied(),
        Some(TabsEvent::Selected(TabId(1)))
    );
    let tabs = m.tabs.clone();
    m.vcx.update(|_, cx| {
        tabs.update(cx, |t, cx| {
            t.update_style(|s| s.orientation = Orientation::Horizontal, cx)
        })
    });
    let (first, second) = (bounds(m.vcx, 1), bounds(m.vcx, 2));
    assert_eq!(second.origin.y, first.origin.y, "back to a row");
}

/// A 64 px strip in both variants, in both themes.
struct Strips(Vec<Entity<Tabs>>);
impl Render for Strips {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(12.))
            .flex()
            .items_start()
            .gap(px(24.))
            .children(self.0.iter().cloned())
    }
}

#[test]
fn vertical_tabs_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(240.), px(220.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let strip = |look, cx: &mut guiraffe_gpui::App| {
                    let store = tabs_store(
                        TabsDoc::new(vec![
                            TabItem::keyed(1, "Instrument").icon(IconName::Settings),
                            TabItem::keyed(2, "Effects").icon(IconName::Folder),
                            TabItem::keyed(3, "Master"),
                            TabItem::keyed(4, "Mixer").tooltip("Mixer (M)"),
                        ]),
                        cx,
                    );
                    store.dispatch_now(SetSelected(Some(TabId(2))), cx);
                    let options = SegmentedStyle {
                        look,
                        ..SegmentedStyle::TABS_VERTICAL
                    };
                    Tabs::with_store(store, options, cx)
                };
                let rows = vec![
                    strip(SegmentedLook::Underline, cx),
                    strip(SegmentedLook::Track, cx),
                ];
                cx.new(|_| Strips(rows))
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "tabs-vertical-light"
        } else {
            "tabs-vertical-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[guiraffe_gpui::test]
fn reselect_is_opt_in_and_carries_its_source(cx: &mut TestAppContext) {
    // Off by default: clicking the selected tab does nothing.
    let m = mount(cx);
    m.vcx.update(|w, cx| w.click(tab_element_id(TabId(1)), cx));
    m.vcx.run_until_parked();
    assert!(m.events.borrow().is_empty());

    let m = mount_with(
        cx,
        SegmentedStyle {
            reselect_events: true,
            ..SegmentedStyle::TABS
        },
    );
    m.vcx.update(|w, cx| w.click(tab_element_id(TabId(1)), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        *m.events.borrow(),
        [TabsEvent::Reselected {
            id: TabId(1),
            source: Source::Pointer
        }]
    );
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(m.tabs.read(cx), cx);
        handle.focus(window, cx);
    });
    m.vcx.simulate_keystrokes("enter");
    assert_eq!(
        m.events.borrow().last().copied(),
        Some(TabsEvent::Reselected {
            id: TabId(1),
            source: Source::Keyboard
        })
    );
    // Another tab still selects; the bus never reselects (nothing changes in the model).
    m.vcx.update(|w, cx| w.click(tab_element_id(TabId(2)), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.events.borrow().last().copied(),
        Some(TabsEvent::Selected(TabId(2)))
    );
    let before = m.events.borrow().len();
    m.vcx.update(|window, cx| {
        ActionBus::dispatch_in(
            m.id,
            &SegmentedAction::select(2).to_action(),
            Source::Script,
            window,
            cx,
        )
        .ok();
    });
    assert_eq!(m.events.borrow().len(), before);
    let selected = m.vcx.update(|_, cx| m.tabs.read(cx).selected_id(cx));
    assert_eq!(selected, Some(TabId(2)));
}

#[guiraffe_gpui::test]
fn accessibility_label_names_the_tab_instead_of_its_visible_label(cx: &mut TestAppContext) {
    let m = mount(cx);
    let store = m.store.clone();
    m.vcx.update(|_, cx| {
        store.dispatch_now(
            SetTabs(vec![
                TabItem::keyed(1, "Ins")
                    .icon(IconName::Settings)
                    .accessibility_label("Instrument"),
                TabItem::keyed(2, "Effects"),
            ]),
            cx,
        )
    });
    m.vcx.run_until_parked();
    let (first, second) = m.vcx.update(|w, cx| {
        w.render_frame(cx);
        (
            w.find(tab_element_id(TabId(1))).label().map(str::to_owned),
            w.find(tab_element_id(TabId(2))).label().map(str::to_owned),
        )
    });
    assert_eq!(first.as_deref(), Some("Instrument"));
    assert_eq!(second.as_deref(), Some("Effects"));
}
