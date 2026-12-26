//! SegmentedControl overflow modes, measured minimum width and bus registration (issue 20).
use std::{cell::RefCell, rc::Rc, time::Duration};

use guiraffe_components::{
    SegmentedAction, SegmentedControl, SegmentedOverflow, overflow::more_button_id,
};
use guiraffe_core::{
    GuiraffeTheme, Scheme, apply,
    protocol::{Action, ActionBus, ControlId, Source},
    widget_value::Value,
};
use guiraffe_gpui::{
    AppContext, Context, ElementId, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size, test::TestWindowExt,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// The event shapes these tests compare, read from the one `SegmentedEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SegmentedEvent {
    Changed(usize),
}

/// A user selection and its source, as these tests compare it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SegmentedSelected {
    index: usize,
    source: Source,
}

fn as_changed(e: &guiraffe_components::SegmentedEvent) -> Option<SegmentedEvent> {
    match *e {
        guiraffe_components::SegmentedEvent::Selected { index, .. } => {
            Some(SegmentedEvent::Changed(index))
        }
        _ => None,
    }
}

fn picked(e: &guiraffe_components::SegmentedEvent) -> Option<SegmentedSelected> {
    match *e {
        guiraffe_components::SegmentedEvent::Selected { index, source, .. } => {
            Some(SegmentedSelected { index, source })
        }
        _ => None,
    }
}

const CATEGORIES: [&str; 10] = [
    "All", "Bass", "Keys", "Leads", "Pads", "Plucks", "Drums", "FX", "Vocals", "Strings",
];

struct Host {
    control: Entity<SegmentedControl>,
    width: f32,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        // A panel of fixed width in a row, as hosts lay it out.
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
    host: Entity<Host>,
    id: ControlId,
    selected: Rc<RefCell<Vec<SegmentedSelected>>>,
    changed: Rc<RefCell<Vec<SegmentedEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext, mode: SegmentedOverflow, width: f32) -> Mounted<'_> {
    cx.update(guiraffe_components::init);
    let selected = Rc::new(RefCell::new(Vec::new()));
    let changed = Rc::new(RefCell::new(Vec::new()));
    let (s, c) = (selected.clone(), changed.clone());
    let mut parts = None;
    let (host, vcx) = cx.add_window_view(|window, cx| {
        let control = SegmentedControl::new(CATEGORIES, cx);
        control.update(cx, |c, cx| c.update_style(|s| s.overflow = mode, cx));
        let id = SegmentedControl::register(&control, "presets/categories", window, cx);
        cx.subscribe(
            &control,
            move |_, _, e: &guiraffe_components::SegmentedEvent, _| {
                s.borrow_mut().extend(picked(e))
            },
        )
        .detach();
        cx.subscribe(
            &control,
            move |_, _, e: &guiraffe_components::SegmentedEvent, _| {
                c.borrow_mut().extend(as_changed(e))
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
        host,
        id,
        selected,
        changed,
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

/// The control's bounds and segment `i`'s, when painted.
fn bounds(
    vcx: &mut VisualTestContext,
    i: usize,
) -> (
    guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>,
    Option<guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>>,
) {
    vcx.update(|w, _| {
        (
            w.find("segmented").bounds(),
            w.try_find(segment(i)).map(|s| s.bounds()),
        )
    })
}

/// Whether segment `i` is painted fully inside the control's visible box.
fn fully_visible(vcx: &mut VisualTestContext, i: usize, inner: Option<&'static str>) -> bool {
    let (outer, seg) = bounds(vcx, i);
    let clip = inner
        .map(|id| vcx.update(|w, _| w.find(id).bounds()))
        .unwrap_or(outer);
    seg.is_some_and(|s| s.left() >= clip.left() - px(0.5) && s.right() <= clip.right() + px(0.5))
}

fn focus(m: &mut Mounted<'_>) {
    let control = m.control.clone();
    m.vcx
        .update(|window, cx| control.read(cx).focus_handle(cx).focus(window, cx));
}

#[guiraffe_gpui::test]
fn min_width_equals_the_laid_out_width(cx: &mut TestAppContext) {
    let m = mount(cx, SegmentedOverflow::Clip, 880.);
    let control = m.control.clone();
    let min = m
        .vcx
        .update(|_, cx| control.read(cx).min_width())
        .unwrap_or_else(|| panic!("measured after the first frame"));
    let (outer, _) = bounds(m.vcx, 0);
    let laid_out = f32::from(outer.size.width);
    assert!(
        (min - laid_out).abs() <= 1.,
        "min_width {min} vs laid out {laid_out}"
    );
    // Every mode's minimum is no wider than the natural width.
    for mode in [
        SegmentedOverflow::Wrap,
        SegmentedOverflow::Menu,
        SegmentedOverflow::Scroll,
    ] {
        m.vcx
            .update(|_, cx| control.update(cx, |c, cx| c.update_style(|s| s.overflow = mode, cx)));
        let (min, natural) = m.vcx.update(|_, cx| {
            let c = control.read(cx);
            (c.min_width(), c.natural_width())
        });
        assert!(min <= natural, "{mode:?}: {min:?} <= {natural:?}");
    }
}

#[guiraffe_gpui::test]
fn clip_paints_nothing_outside_the_bounds(cx: &mut TestAppContext) {
    let m = mount(cx, SegmentedOverflow::Clip, 240.);
    let (outer, _) = bounds(m.vcx, 0);
    assert!(
        f32::from(outer.size.width) <= 240.5,
        "the control takes the width it is given"
    );
    // Its root clips (overflow hidden): the last segment is laid out past the edge but its
    // hitbox is masked, so a click past the bounds selects nothing.
    m.vcx.simulate_click(
        guiraffe_gpui::point(outer.right() + px(20.), outer.center().y),
        Default::default(),
    );
    m.vcx.run_until_parked();
    assert!(m.selected.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn menu_keyboard_keeps_the_selection_visible_and_the_menu_selects(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedOverflow::Menu, 260.);
    assert!(
        m.vcx
            .update(|w, _| w.try_find(more_button_id("segmented")).is_some())
    );
    assert!(
        !fully_visible(m.vcx, 9, None),
        "the last category is in the menu"
    );
    focus(&mut m);
    m.vcx.simulate_keystrokes("end");
    frames(m.vcx, 2);
    assert!(
        fully_visible(m.vcx, 9, None),
        "End selects and shows Strings"
    );
    for _ in 0..3 {
        m.vcx.simulate_keystrokes("left");
    }
    frames(m.vcx, 2);
    assert!(fully_visible(m.vcx, 6, None));
    m.vcx.simulate_keystrokes("home");
    frames(m.vcx, 2);
    assert!(fully_visible(m.vcx, 0, None));
    let keys: Vec<_> = m
        .selected
        .borrow()
        .iter()
        .map(|e| (e.index, e.source))
        .collect();
    assert_eq!(
        keys,
        [
            (9, Source::Keyboard),
            (8, Source::Keyboard),
            (7, Source::Keyboard),
            (6, Source::Keyboard),
            (0, Source::Keyboard)
        ]
    );
    m.selected.borrow_mut().clear();
    // The menu's first item is the first hidden category.
    let first_hidden = (0..10)
        .find(|i| !fully_visible(m.vcx, *i, None))
        .unwrap_or_else(|| panic!("something hidden"));
    m.vcx
        .update(|w, cx| w.click(more_button_id("segmented"), cx));
    m.vcx.run_until_parked();
    frames(m.vcx, 1);
    m.vcx.update(|w, cx| w.click(ElementId::Integer(0), cx));
    m.vcx.run_until_parked();
    assert_eq!(
        *m.selected.borrow(),
        [SegmentedSelected {
            index: first_hidden,
            source: Source::Pointer
        }]
    );
}

#[guiraffe_gpui::test]
fn scroll_keyboard_keeps_the_selection_visible(cx: &mut TestAppContext) {
    let mut m = mount(cx, SegmentedOverflow::Scroll, 260.);
    focus(&mut m);
    m.vcx.simulate_keystrokes("end");
    frames(m.vcx, 3);
    assert!(
        fully_visible(m.vcx, 9, Some("segmented-scroll")),
        "scrolled to the end"
    );
    assert!(
        m.vcx
            .update(|w, _| w.try_find("segmented-scroll-left").is_some()),
        "the left arrow shows when there is more on the left"
    );
    m.vcx.simulate_keystrokes("home");
    frames(m.vcx, 3);
    assert!(fully_visible(m.vcx, 0, Some("segmented-scroll")));
    assert!(
        m.vcx
            .update(|w, _| w.try_find("segmented-scroll-left").is_none())
    );
    assert!(
        m.vcx
            .update(|w, _| w.try_find("segmented-scroll-right").is_some())
    );
    // The right arrow scrolls without changing the selection.
    m.vcx.update(|w, cx| w.click("segmented-scroll-right", cx));
    frames(m.vcx, 2);
    assert!(!fully_visible(m.vcx, 0, Some("segmented-scroll")));
    assert_eq!(
        m.vcx
            .update(|_, cx| m.control.read(cx).selected_index(cx).unwrap_or(0)),
        0
    );
}

#[guiraffe_gpui::test]
fn wrap_puts_every_segment_inside_on_more_rows(cx: &mut TestAppContext) {
    let m = mount(cx, SegmentedOverflow::Wrap, 260.);
    let (outer, _) = bounds(m.vcx, 0);
    let mut rows = Vec::new();
    for i in 0..10 {
        assert!(fully_visible(m.vcx, i, None), "segment {i} inside");
        let (_, seg) = bounds(m.vcx, i);
        let seg = seg.unwrap_or_else(|| panic!("painted"));
        assert!(seg.bottom() <= outer.bottom() + px(0.5));
        rows.push(f32::from(seg.top()));
    }
    rows.dedup();
    assert!(rows.len() >= 2, "wrapped onto {} rows", rows.len());
    // The indicator sits on the selected segment's row.
    let control = m.control.clone();
    m.vcx
        .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(Some(9), cx)));
    frames(m.vcx, 40);
    let indicator = m
        .vcx
        .debug_bounds("segment-indicator")
        .unwrap_or_else(|| panic!("indicator"));
    let (_, seg) = bounds(m.vcx, 9);
    let seg = seg.unwrap_or_else(|| panic!("painted"));
    assert!((f32::from(indicator.top() - seg.top())).abs() < 1.);
    assert!((f32::from(indicator.left() - seg.left())).abs() < 1.);
}

#[guiraffe_gpui::test]
fn bus_select_equals_pointer_selection_and_host_writes_dont_echo(cx: &mut TestAppContext) {
    let pointer = {
        let m = mount(cx, SegmentedOverflow::Clip, 880.);
        m.vcx.update(|w, cx| w.click(segment(3), cx));
        m.vcx.run_until_parked();
        let control = m.control.clone();
        let snap = m.vcx.update(|w, cx| ActionBus::query_in(m.id, w, cx));
        let got = m.selected.take();
        assert_eq!(
            m.vcx
                .update(|_, cx| control.read(cx).selected_index(cx).unwrap_or(0)),
            3
        );
        (got, snap)
    };
    let bus = {
        let m = mount(cx, SegmentedOverflow::Clip, 880.);
        let id = m.id;
        m.vcx
            .update(|w, cx| {
                ActionBus::dispatch_in(
                    id,
                    &SegmentedAction::select_index(3).to_action(),
                    Source::Script,
                    w,
                    cx,
                )
            })
            .unwrap_or_else(|e| panic!("{e:?}"));
        let snap = m.vcx.update(|w, cx| ActionBus::query_in(id, w, cx));
        // A label selects too, and next/previous step.
        m.vcx
            .update(|w, cx| {
                ActionBus::dispatch_in(
                    id,
                    &Action {
                        name: "select".into(),
                        payload: Value::Str("Strings".into()),
                    },
                    Source::Script,
                    w,
                    cx,
                )
            })
            .unwrap_or_else(|e| panic!("{e:?}"));
        m.vcx
            .update(|w, cx| {
                ActionBus::dispatch_in(
                    id,
                    &SegmentedAction::Previous.to_action(),
                    Source::Script,
                    w,
                    cx,
                )
            })
            .unwrap_or_else(|e| panic!("{e:?}"));
        let got = m.selected.take();
        // Host writes never echo.
        let control = m.control.clone();
        m.vcx
            .update(|_, cx| control.update(cx, |c, cx| c.set_selected_index(Some(1), cx)));
        m.vcx.run_until_parked();
        assert!(m.selected.borrow().is_empty());
        assert_eq!(
            m.changed.borrow().len(),
            3,
            "Changed for each user selection only"
        );
        (got, snap)
    };
    assert_eq!(
        pointer.0,
        [SegmentedSelected {
            index: 3,
            source: Source::Pointer
        }]
    );
    assert_eq!(
        bus.0[0],
        SegmentedSelected {
            index: 3,
            source: Source::Script
        }
    );
    assert_eq!(bus.0[1].index, 9);
    assert_eq!(bus.0[2].index, 8);
    assert_eq!(pointer.1, bus.1, "the same snapshot");
    let snap = pointer.1.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(snap.label.as_deref(), Some("Leads"));
}

#[guiraffe_gpui::test]
fn a_resize_that_keeps_the_split_rerenders_nothing(cx: &mut TestAppContext) {
    let m = mount(cx, SegmentedOverflow::Menu, 260.);
    let notified = Rc::new(std::cell::Cell::new(0));
    let count = notified.clone();
    let control = m.control.clone();
    m.vcx.update(|_, cx| {
        cx.observe(&control, move |_, _| count.set(count.get() + 1))
            .detach()
    });
    let host = m.host.clone();
    m.vcx.update(|_, cx| {
        host.update(cx, |h, cx| {
            h.width = 262.;
            cx.notify();
        })
    });
    frames(m.vcx, 3);
    assert_eq!(notified.get(), 0);
}

#[test]
fn segmented_overflow_modes_light_and_dark() {
    struct Modes(Vec<Entity<SegmentedControl>>);
    impl Render for Modes {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let s = GuiraffeTheme::global(cx).surfaces();
            div()
                .size_full()
                .bg(s.body.to_hsla())
                .text_color(s.text.to_hsla())
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(
                    self.0
                        .iter()
                        .map(|c| div().w(px(280.)).flex().child(c.clone())),
                )
        }
    }
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(300.), px(270.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let controls = [
                    SegmentedOverflow::Clip,
                    SegmentedOverflow::Scroll,
                    SegmentedOverflow::Wrap,
                    SegmentedOverflow::Menu,
                ]
                .into_iter()
                .map(|mode| {
                    let c = SegmentedControl::new(CATEGORIES, cx);
                    c.update(cx, |c, cx| {
                        c.update_style(|s| s.overflow = mode, cx);
                        c.set_selected_index(Some(2), cx);
                    });
                    c
                })
                .collect();
                cx.new(|_| Modes(controls))
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "segmented-overflow-light"
        } else {
            "segmented-overflow-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
