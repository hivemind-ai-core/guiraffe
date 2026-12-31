//! SegmentedControl item features (issue 205): icon segments (icon only, icon plus label),
//! a tooltip per segment, no selection (a mixed selection) and disabled segments, in every
//! overflow mode.
use std::{cell::RefCell, rc::Rc, time::Duration};

use guiraffe_components::{
    SegmentedAction, SegmentedControl, SegmentedItem, SegmentedOverflow, overflow::more_button_id,
    segmented::segment_height,
};
use guiraffe_core::{
    GuiraffeTheme, Size,
    protocol::{ActionBus, ActionError, ControlId, Source},
    widget_value::Value,
};
use guiraffe_gpui::{
    Context, ElementId, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size, test::TestWindowExt,
};
use guiraffe_icons::IconName;

/// A user selection and its source, as these tests compare it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SegmentedSelected {
    index: usize,
    source: Source,
}

fn picked(e: &guiraffe_components::SegmentedEvent) -> Option<SegmentedSelected> {
    match *e {
        guiraffe_components::SegmentedEvent::Selected { index, source, .. } => {
            Some(SegmentedSelected { index, source })
        }
        _ => None,
    }
}

fn tools() -> Vec<SegmentedItem> {
    vec![
        SegmentedItem::new("Select")
            .icon(IconName::Search)
            .icon_only()
            .tooltip("Select (V)"),
        SegmentedItem::new("Draw").icon(IconName::Plus),
        SegmentedItem::new("Erase")
            .icon(IconName::Close)
            .icon_only()
            .disabled(true),
        SegmentedItem::new("Linear"),
    ]
}

struct Host {
    control: Entity<SegmentedControl>,
    width: f32,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(8.))
            .flex()
            .items_start()
            .child(div().w(px(self.width)).flex().child(self.control.clone()))
    }
}

struct Mounted<'a> {
    control: Entity<SegmentedControl>,
    id: ControlId,
    selected: Rc<RefCell<Vec<SegmentedSelected>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(
    cx: &mut TestAppContext,
    items: Vec<SegmentedItem>,
    mode: SegmentedOverflow,
    width: f32,
) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let selected = Rc::new(RefCell::new(Vec::new()));
    let s = selected.clone();
    let mut parts = None;
    let (_host, vcx) = cx.add_window_view(|window, cx| {
        let control = SegmentedControl::new(items, cx);
        control.update(cx, |c, cx| {
            c.update_style(|s| s.overflow = mode, cx);
            c.update_style(|s| s.size = Some(Size::Sm), cx);
        });
        let id = SegmentedControl::register(&control, "dopesheet/tool", window, cx);
        cx.subscribe(
            &control,
            move |_, _, e: &guiraffe_components::SegmentedEvent, _| {
                s.borrow_mut().extend(picked(e))
            },
        )
        .detach();
        parts = Some((control.clone(), id));
        Host { control, width }
    });
    vcx.simulate_resize(size(px(900.), px(200.)));
    vcx.run_until_parked();
    let (control, id) = parts.unwrap_or_else(|| panic!("mounted"));
    let m = Mounted {
        control,
        id,
        selected,
        vcx,
    };
    frames(m.vcx, 3);
    m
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

fn segment(i: usize) -> ElementId {
    ElementId::NamedInteger("segment".into(), i as u64)
}

fn focus(m: &mut Mounted<'_>) {
    let control = m.control.clone();
    m.vcx
        .update(|window, cx| control.read(cx).focus_handle(cx).focus(window, cx));
}

fn picks(m: &Mounted<'_>) -> Vec<(usize, Source)> {
    m.selected
        .borrow()
        .iter()
        .map(|e| (e.index, e.source))
        .collect()
}

#[guiraffe_gpui::test]
fn icon_segments_are_named_by_their_label_and_measured(cx: &mut TestAppContext) {
    let m = mount(cx, tools(), SegmentedOverflow::Clip, 880.);
    let control = m.control.clone();
    m.vcx.update(|w, _| {
        // Icon only: the label is still the accessible name, the tooltip the description.
        let select = w.find(segment(0));
        assert_eq!(select.label(), Some("Select"));
        let erase = w.find(segment(2));
        assert_eq!(erase.label(), Some("Erase"));
        assert_eq!(erase.disabled(), Some(true));
        assert_ne!(w.find(segment(1)).disabled(), Some(true));
    });
    let min = m
        .vcx
        .update(|_, cx| control.read(cx).min_width())
        .unwrap_or_else(|| panic!("measured"));
    let outer = m.vcx.update(|w, _| w.find("segmented").bounds());
    let laid_out = f32::from(outer.size.width);
    assert!(
        (min - laid_out).abs() <= 1.,
        "min_width {min} vs laid out {laid_out}"
    );
    // In a row that isn't stretched, an icon-only segment is square.
    let m2 = mount(cx, tools(), SegmentedOverflow::Scroll, 880.);
    let erase = m2.vcx.update(|w, _| w.find(segment(2)).bounds());
    let h = segment_height(Size::Sm);
    assert!((f32::from(erase.size.width) - h).abs() <= 0.5, "{erase:?}");
    assert!((f32::from(erase.size.height) - h).abs() <= 0.5);
}

#[guiraffe_gpui::test]
fn a_segment_tooltip_shows_on_hover(cx: &mut TestAppContext) {
    let m = mount(cx, tools(), SegmentedOverflow::Clip, 880.);
    m.vcx.update(|w, cx| w.hover(segment(0), cx));
    m.vcx.executor().advance_clock(Duration::from_millis(800));
    m.vcx.run_until_parked();
    m.vcx.update(|w, cx| w.render_frame(cx));
    assert!(
        m.vcx.debug_bounds("segment-tooltip").is_some(),
        "tooltip shows on hover"
    );
    // A text segment without a tooltip shows none.
    m.vcx.update(|w, cx| w.hover(segment(3), cx));
    m.vcx.executor().advance_clock(Duration::from_millis(800));
    m.vcx.run_until_parked();
    m.vcx.update(|w, cx| w.render_frame(cx));
    assert!(m.vcx.debug_bounds("segment-tooltip").is_none());
}

#[guiraffe_gpui::test]
fn long_segment_tooltips_wrap_by_default(cx: &mut TestAppContext) {
    let help = "Draw a new shape by dragging in the canvas. Hold Shift to keep the sides \
        equal. Release the pointer to finish drawing.";
    let items = vec![
        SegmentedItem::new("Draw").tooltip(help),
        SegmentedItem::new("Erase").tooltip("Erase"),
    ];
    let m = mount(cx, items, SegmentedOverflow::Clip, 880.);
    let mut measure = |index| {
        m.vcx.update(|w, cx| w.hover(segment(index), cx));
        m.vcx.executor().advance_clock(Duration::from_millis(800));
        m.vcx.run_until_parked();
        m.vcx.update(|w, cx| {
            w.render_frame(cx);
            w.find("tooltip-popup").bounds().size
        })
    };
    let long = measure(0);
    let short = measure(1);
    assert!(long.width <= px(321.), "{long:?}");
    assert!(long.height > short.height, "{long:?}, {short:?}");
}

#[guiraffe_gpui::test]
fn disabled_segments_refuse_pointer_bus_and_keyboard(cx: &mut TestAppContext) {
    let mut m = mount(cx, tools(), SegmentedOverflow::Clip, 880.);
    let control = m.control.clone();
    m.vcx.update(|w, cx| w.click(segment(2), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.vcx
            .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
        0
    );
    let id = m.id;
    let err = m.vcx.update(|w, cx| {
        ActionBus::dispatch_in(
            id,
            &SegmentedAction::select_index(2).to_action(),
            Source::Script,
            w,
            cx,
        )
    });
    assert_eq!(err.err(), Some(ActionError::Disabled));
    // The keyboard skips it: Draw → Linear, and back.
    focus(&mut m);
    m.vcx.simulate_keystrokes("right right");
    assert_eq!(
        m.vcx
            .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
        3
    );
    m.vcx.simulate_keystrokes("left");
    assert_eq!(
        m.vcx
            .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
        1
    );
    assert_eq!(
        picks(&m),
        [
            (1, Source::Keyboard),
            (3, Source::Keyboard),
            (1, Source::Keyboard)
        ]
    );
    // A window-free host write enables it again.
    m.vcx.update(|_, cx| {
        control.update(cx, |c, cx| {
            c.set_item_disabled(guiraffe_components::SegmentId(2), false, cx)
        })
    });
    m.vcx.update(|w, cx| w.click(segment(2), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.vcx
            .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
        2
    );
    // End lands on the last enabled segment once Linear is disabled.
    m.vcx.update(|_, cx| {
        control.update(cx, |c, cx| {
            c.set_item_disabled(guiraffe_components::SegmentId(3), true, cx)
        })
    });
    m.vcx.simulate_keystrokes("home end");
    assert_eq!(
        m.vcx
            .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
        2
    );
}

#[guiraffe_gpui::test]
fn no_selection_hides_the_indicator_and_the_keyboard_starts_at_an_end(cx: &mut TestAppContext) {
    let mut m = mount(cx, tools(), SegmentedOverflow::Clip, 880.);
    let control = m.control.clone();
    let id = m.id;
    assert!(m.vcx.debug_bounds("segment-indicator").is_some());
    m.vcx
        .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(None, cx)));
    frames(m.vcx, 2);
    assert!(
        m.vcx.debug_bounds("segment-indicator").is_none(),
        "mixed: no indicator"
    );
    assert!(m.selected.borrow().is_empty(), "host writes never echo");
    let snap = m.vcx.update(|w, cx| ActionBus::query_in(id, w, cx));
    let snap = snap.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(snap.value, None);
    assert_eq!(snap.label, None);
    assert_eq!(snap.selected.as_deref(), Some(&[][..]));
    m.vcx.update(|w, _| {
        for i in 0..4 {
            assert_eq!(w.find(segment(i)).selected(), Some(false), "segment {i}");
        }
    });
    assert_eq!(
        m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
        None
    );
    // ← from no selection picks the last enabled segment.
    focus(&mut m);
    m.vcx.simulate_keystrokes("left");
    frames(m.vcx, 2);
    assert_eq!(
        m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
        Some(3)
    );
    assert!(m.vcx.debug_bounds("segment-indicator").is_some());
    // → from no selection picks the first, through the bus as `next`.
    m.vcx
        .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(None, cx)));
    m.vcx
        .update(|w, cx| {
            ActionBus::dispatch_in(
                id,
                &SegmentedAction::Next.to_action(),
                Source::Script,
                w,
                cx,
            )
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
        Some(0)
    );
    assert_eq!(picks(&m), [(3, Source::Keyboard), (0, Source::Script)]);
    // A pointer press selects from no selection too.
    m.vcx
        .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(None, cx)));
    m.vcx.update(|w, cx| w.click(segment(1), cx));
    m.vcx.run_until_parked();
    let snap = m.vcx.update(|w, cx| ActionBus::query_in(id, w, cx));
    let snap = snap.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(snap.value, Some(Value::Num(1.)));
    assert_eq!(snap.label.as_deref(), Some("Draw"));
}

#[guiraffe_gpui::test]
fn overflow_modes_keep_working_with_icons_disabled_and_no_selection(cx: &mut TestAppContext) {
    let many: Vec<SegmentedItem> = (0..10)
        .map(|i| {
            let item = SegmentedItem::new(format!("Tool {i}")).icon(IconName::Star);
            match i {
                8 => item.disabled(true),
                9 => item.icon_only().tooltip("Last (L)"),
                _ => item,
            }
        })
        .collect();
    for mode in [
        SegmentedOverflow::Clip,
        SegmentedOverflow::Scroll,
        SegmentedOverflow::Wrap,
        SegmentedOverflow::Menu,
    ] {
        let mut m = mount(cx, many.clone(), mode, 260.);
        let control = m.control.clone();
        let (min, natural) = m.vcx.update(|_, cx| {
            let c = control.read(cx);
            (c.min_width(), c.natural_width())
        });
        assert!(min <= natural, "{mode:?}: {min:?} <= {natural:?}");
        m.vcx
            .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(None, cx)));
        frames(m.vcx, 2);
        assert!(
            m.vcx.debug_bounds("segment-indicator").is_none(),
            "{mode:?}: no indicator with no selection"
        );
        // End skips the disabled Tool 8 only when it is last; here Tool 9 is enabled.
        focus(&mut m);
        m.vcx.simulate_keystrokes("end left");
        frames(m.vcx, 2);
        assert_eq!(
            m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
            Some(7),
            "{mode:?}: ← from Tool 9 skips the disabled Tool 8"
        );
        if mode != SegmentedOverflow::Clip {
            let seg = m
                .vcx
                .update(|w, _| w.try_find(segment(7)).map(|s| s.bounds()));
            assert!(seg.is_some(), "{mode:?}: the selection is shown");
        }
        assert!(
            m.vcx.debug_bounds("segment-indicator").is_some(),
            "{mode:?}: the indicator is back"
        );
    }
}

#[guiraffe_gpui::test]
fn the_menu_lists_hidden_disabled_segments_as_disabled(cx: &mut TestAppContext) {
    let many: Vec<SegmentedItem> = (0..10)
        .map(|i| SegmentedItem::new(format!("Tool {i}")).disabled(i > 0))
        .collect();
    let m = mount(cx, many, SegmentedOverflow::Menu, 260.);
    m.vcx
        .update(|w, cx| w.click(more_button_id("segmented"), cx));
    m.vcx.run_until_parked();
    frames(m.vcx, 1);
    // Only Tool 0 (selected, pinned in the row) is enabled: the first hidden item, a
    // disabled one, selects nothing.
    let hidden = m
        .vcx
        .update(|w, _| (1..10).any(|i| w.try_find(segment(i)).is_none()));
    assert!(hidden, "something is in the menu");
    m.vcx.update(|w, cx| w.click(ElementId::Integer(0), cx));
    m.vcx.run_until_parked();
    assert!(
        m.selected.borrow().is_empty(),
        "a disabled menu item selects nothing"
    );
    let control = m.control.clone();
    assert_eq!(
        m.vcx.update(|_, cx| control.read(cx).selected_index(cx)),
        Some(0)
    );
}
