//! One SegmentedControl, many styles (#235): accessibility roles per style, keyboard in
//! both activation modes and both orientations, the vertical segmented radio group
//! (daw#1137: icon-only segments, tooltips, Up/Down), chips, and a restyle in place.
use std::{cell::RefCell, rc::Rc, time::Duration};

use guiraffe_components::{
    Orientation, SegmentId, SegmentedActivation, SegmentedControl, SegmentedEvent, SegmentedItem,
    SegmentedStyle,
    segmented::{chip_element_id, segment_element_id, tab_element_id},
};
use guiraffe_core::{
    GuiraffeTheme,
    protocol::{ActionBus, Source},
};
use guiraffe_gpui::{
    Context, Entity, Focusable, IntoElement, ParentElement, Render, Role, Styled, TestAppContext,
    VisualTestContext, Window, div, px, size,
    test::{TestQueryExt, TestWindowExt},
};
use guiraffe_icons::IconName;

struct Host(Entity<SegmentedControl>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(8.))
            .flex()
            .items_start()
            .child(self.0.clone())
    }
}

fn mixer() -> Vec<SegmentedItem> {
    vec![
        SegmentedItem::new("Compact")
            .icon(IconName::Minus)
            .icon_only()
            .tooltip("Compact strips"),
        SegmentedItem::new("Normal")
            .icon(IconName::Menu)
            .icon_only(),
        SegmentedItem::new("Wide")
            .icon(IconName::PanelLeft)
            .icon_only(),
    ]
}

struct Mounted<'a> {
    control: Entity<SegmentedControl>,
    events: Rc<RefCell<Vec<SegmentedEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext, items: Vec<SegmentedItem>, style: SegmentedStyle) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let events = Rc::new(RefCell::new(Vec::new()));
    let ev = events.clone();
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let control = SegmentedControl::new(items, cx);
        control.update(cx, |c, cx| c.set_style(style, cx));
        SegmentedControl::register(&control, "test/strip", window, cx);
        cx.subscribe(&control, move |_, _, e: &SegmentedEvent, _| {
            ev.borrow_mut().push(*e)
        })
        .detach();
        built = Some(control.clone());
        Host(control)
    });
    vcx.simulate_resize(size(px(600.), px(300.)));
    vcx.run_until_parked();
    let control = built.unwrap_or_else(|| panic!("mounted"));
    vcx.update(|window, cx| control.read(cx).focus_handle(cx).focus(window, cx));
    vcx.run_until_parked();
    Mounted {
        control,
        events,
        vcx,
    }
}

fn selected(m: &mut Mounted<'_>) -> Option<usize> {
    let control = m.control.clone();
    m.vcx.update(|_, cx| control.read(cx).selected_index(cx))
}

fn frames(vcx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        vcx.executor().advance_clock(Duration::from_millis(16));
        vcx.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
        vcx.run_until_parked();
    }
}

#[guiraffe_gpui::test]
fn every_preset_announces_its_role(cx: &mut TestAppContext) {
    let cases = [
        (SegmentedStyle::TABS, "tabs", Role::TabList, Role::Tab),
        (
            SegmentedStyle::TABS_VERTICAL,
            "tabs",
            Role::TabList,
            Role::Tab,
        ),
        (SegmentedStyle::PILL_TABS, "tabs", Role::TabList, Role::Tab),
        (
            SegmentedStyle::SEGMENTED,
            "segmented",
            Role::RadioGroup,
            Role::RadioButton,
        ),
        (
            SegmentedStyle::CHIPS,
            "chips",
            Role::RadioGroup,
            Role::RadioButton,
        ),
    ];
    for (style, root, group, item) in cases {
        let m = mount(cx, vec!["A".into(), "B".into()], style);
        m.vcx.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(w.find(root).role(), Some(group), "{style:?}");
            let b = w.find_by_label("B");
            assert_eq!(b.role(), Some(item), "{style:?}");
            assert_eq!(b.selected(), Some(false));
            assert_eq!(w.find_by_label("A").selected(), Some(true));
        });
    }
}

#[guiraffe_gpui::test]
fn follows_focus_selects_on_arrows_in_a_row_and_a_column(cx: &mut TestAppContext) {
    for orientation in [Orientation::Horizontal, Orientation::Vertical] {
        let style = SegmentedStyle {
            orientation,
            ..SegmentedStyle::SEGMENTED
        };
        let mut m = mount(cx, mixer(), style);
        let (next, prev, other) = match orientation {
            Orientation::Horizontal => ("right", "left", "down"),
            Orientation::Vertical => ("down", "up", "right"),
        };
        m.vcx.simulate_keystrokes(other);
        assert_eq!(
            selected(&mut m),
            Some(0),
            "{orientation:?}: the other axis is the host's"
        );
        m.vcx.simulate_keystrokes(next);
        assert_eq!(selected(&mut m), Some(1), "{orientation:?}");
        m.vcx.simulate_keystrokes(&format!("{next} {next}"));
        assert_eq!(selected(&mut m), Some(2), "{orientation:?}: never wraps");
        m.vcx.simulate_keystrokes(prev);
        m.vcx.simulate_keystrokes("home");
        assert_eq!(selected(&mut m), Some(0));
        let picks: Vec<(usize, Source)> = m
            .events
            .borrow()
            .iter()
            .filter_map(|e| match *e {
                SegmentedEvent::Selected { index, source, .. } => Some((index, source)),
                _ => None,
            })
            .collect();
        assert_eq!(
            picks,
            [
                (1, Source::Keyboard),
                (2, Source::Keyboard),
                (1, Source::Keyboard),
                (0, Source::Keyboard)
            ],
            "{orientation:?}"
        );
    }
}

#[guiraffe_gpui::test]
fn manual_activation_moves_focus_then_enter_selects_in_a_row_and_a_column(cx: &mut TestAppContext) {
    for orientation in [Orientation::Horizontal, Orientation::Vertical] {
        let style = SegmentedStyle {
            orientation,
            activation: SegmentedActivation::Manual,
            ..SegmentedStyle::SEGMENTED
        };
        let mut m = mount(cx, mixer(), style);
        let next = match orientation {
            Orientation::Horizontal => "right",
            Orientation::Vertical => "down",
        };
        m.vcx.simulate_keystrokes(&format!("{next} {next}"));
        assert_eq!(
            selected(&mut m),
            Some(0),
            "{orientation:?}: arrows only move focus"
        );
        let control = m.control.clone();
        assert_eq!(
            m.vcx.update(|_, cx| control.read(cx).focused_item()),
            Some(SegmentId(2))
        );
        assert!(m.events.borrow().is_empty());
        m.vcx.simulate_keystrokes("space");
        assert_eq!(selected(&mut m), Some(2), "{orientation:?}: Space selects");
        m.vcx.simulate_keystrokes("home enter");
        assert_eq!(selected(&mut m), Some(0), "{orientation:?}: Enter selects");
    }
}

#[guiraffe_gpui::test]
fn tabs_can_follow_focus_too(cx: &mut TestAppContext) {
    let style = SegmentedStyle {
        activation: SegmentedActivation::FollowsFocus,
        ..SegmentedStyle::TABS
    };
    let mut m = mount(cx, vec!["A".into(), "B".into(), "C".into()], style);
    m.vcx.simulate_keystrokes("right");
    assert_eq!(selected(&mut m), Some(1));
    m.vcx.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(tab_element_id(SegmentId(1))).role(), Some(Role::Tab));
    });
}

/// daw#1137: Passage's mixer density switch.
#[guiraffe_gpui::test]
fn the_vertical_segmented_radio_group_stacks_icon_segments_with_tooltips(cx: &mut TestAppContext) {
    let style = SegmentedStyle {
        orientation: Orientation::Vertical,
        ..SegmentedStyle::SEGMENTED
    };
    let mut m = mount(cx, mixer(), style);
    frames(m.vcx, 3);
    let (a, b) = m.vcx.update(|w, _| {
        (
            w.find(segment_element_id(0)).bounds(),
            w.find(segment_element_id(1)).bounds(),
        )
    });
    assert!(b.origin.y > a.origin.y, "stacked: {a:?} {b:?}");
    assert_eq!(a.origin.x, b.origin.x);
    m.vcx.update(|w, _| {
        assert_eq!(w.find(segment_element_id(1)).label(), Some("Normal"));
        assert_eq!(w.find("segmented").role(), Some(Role::RadioGroup));
    });
    // The indicator follows the selection down the column.
    let before = m.vcx.debug_bounds("segment-indicator");
    m.vcx.simulate_keystrokes("down");
    frames(m.vcx, 40);
    let after = m.vcx.debug_bounds("segment-indicator");
    let (before, after) = (
        before.unwrap_or_else(|| panic!("indicator")),
        after.unwrap_or_else(|| panic!("indicator")),
    );
    assert!(after.origin.y > before.origin.y, "{before:?} -> {after:?}");
    // An icon-only segment shows its tooltip on hover.
    m.vcx.update(|w, cx| w.hover(segment_element_id(0), cx));
    m.vcx.executor().advance_clock(Duration::from_millis(800));
    m.vcx.run_until_parked();
    m.vcx.update(|w, cx| w.render_frame(cx));
    assert!(m.vcx.debug_bounds("segment-tooltip").is_some());
    assert_eq!(selected(&mut m), Some(1));
}

#[guiraffe_gpui::test]
fn chips_select_one_and_take_set_value_by_index(cx: &mut TestAppContext) {
    let m = mount(
        cx,
        vec!["Daily".into(), "Weekly".into()],
        SegmentedStyle::CHIPS,
    );
    m.vcx.update(|w, cx| w.click(chip_element_id(1), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        *m.events.borrow(),
        [SegmentedEvent::Selected {
            id: SegmentId(1),
            index: 1,
            source: Source::Pointer
        }]
    );
    m.vcx.update(|w, cx| {
        let id = guiraffe_core::protocol::ControlId::lookup("test/strip", cx)
            .unwrap_or_else(|| panic!("registered"));
        let action = guiraffe_core::protocol::Action {
            name: guiraffe_core::protocol::names::SET_VALUE.into(),
            payload: guiraffe_core::widget_value::Value::Num(0.),
        };
        ActionBus::dispatch_in(id, &action, Source::Script, w, cx)
            .unwrap_or_else(|e| panic!("{e:?}"));
    });
    let control = m.control.clone();
    assert_eq!(
        m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
        Some(0)
    );
}

#[guiraffe_gpui::test]
fn a_restyle_keeps_the_selection_and_never_emits(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        vec!["A".into(), "B".into(), "C".into()],
        SegmentedStyle::SEGMENTED,
    );
    let control = m.control.clone();
    m.vcx
        .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(Some(2), cx)));
    for (_, style) in SegmentedStyle::PRESETS {
        m.vcx
            .update(|_, cx| control.update(cx, |c, cx| c.set_style(style, cx)));
        frames(m.vcx, 2);
        assert_eq!(selected(&mut m), Some(2), "{style:?}");
    }
    assert!(m.events.borrow().is_empty());
}
