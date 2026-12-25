//! ValueControl per-frame gates (#231): a fed (live marker) or host-set control, and a
//! dragged one, allocate no more per frame than the controls it replaced.
//!
//! The ceilings are the medians measured on the replaced controls (`KnobControl`,
//! `SliderControl` over the kit slider) with this same harness, on 2026-12-01 at 880c6a62:
//! fed knob 59, host-set knob 178, host-set slider 151, dragged knob 187, dragged slider 152.
//! The old slider had no live feed and the old fader the kit slider's drag, so a fed slider
//! is held to the fed knob's ceiling and a dragged fader to the dragged slider's.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_components::controls::{ValueControl, ValueStyle};
use guiraffe_components::mapping::{Curve, Unit, ValueMap};
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PlatformInput, Render, Styled,
    Window, WindowHandle, div, point, px, size,
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const FED_KNOB: u64 = 59;
const SET_KNOB: u64 = 178;
const SET_SLIDER: u64 = 151;
const DRAG_KNOB: u64 = 187;
const DRAG_SLIDER: u64 = 152;

fn cutoff() -> ValueMap {
    ValueMap::new(20.0, 20_000.0)
        .curve(Curve::Log)
        .unit(Unit::Hertz)
        .default_to(1_000.0)
}

fn app() -> HeadlessAppContext {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_components::init);
    app
}

struct Root {
    control: Entity<ValueControl>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p(px(10.)).w(px(180.)).child(self.control.clone())
    }
}

fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

fn mount(
    app: &mut HeadlessAppContext,
    style: ValueStyle,
) -> (WindowHandle<Root>, Entity<ValueControl>) {
    let handle = app
        .open_window(size(px(200.), px(160.)), move |window, cx| {
            let control = ValueControl::new()
                .mapping(cutoff())
                .style(style)
                .build(window, cx);
            cx.new(|_| Root { control })
        })
        .expect("window");
    app.run_until_parked();
    let control = app
        .update_window(handle.into(), |_, window, cx| {
            window
                .root::<Root>()
                .flatten()
                .expect("root")
                .read(cx)
                .control
                .clone()
        })
        .expect("live");
    (handle, control)
}

fn input(app: &mut HeadlessAppContext, h: WindowHandle<Root>, e: PlatformInput) {
    app.update_window(h.into(), |_, window, cx| {
        window.dispatch_event(e, cx);
    })
    .ok();
}

/// Median allocations of `step` and the frame it causes, after a warm-up.
fn per_frame(
    app: &mut HeadlessAppContext,
    mut step: impl FnMut(&mut HeadlessAppContext, usize),
) -> u64 {
    let mut counts = Vec::new();
    for i in 0..15 {
        let (_, c) = count_allocations(|| {
            step(app, i);
            app.run_until_parked();
        })
        .expect("scope");
        if i >= 4 {
            counts.push(c.allocations);
        }
    }
    median(counts)
}

fn fed(style: ValueStyle) -> u64 {
    let mut app = app();
    let (h, control) = mount(&mut app, style);
    let feed = app.update(|cx| control.update(cx, |c, cx| c.live_cell(cx)));
    app.run_until_parked();
    per_frame(&mut app, |app, i| {
        app.update_window(h.into(), |_, _, cx| {
            feed.set(Some(200.0 + i as f64 * 50.0));
            guiraffe_core::live::LivePublisher::publish(cx);
        })
        .ok();
    })
}

fn set(style: ValueStyle) -> u64 {
    let mut app = app();
    let (h, control) = mount(&mut app, style);
    per_frame(&mut app, |app, i| {
        app.update_window(h.into(), |_, _, cx| {
            control.update(cx, |c, cx| c.set_value(200.0 + i as f64 * 50.0, cx))
        })
        .ok();
    })
}

/// A drag from `at` towards larger values (up, or right when `!up`); returns the median
/// per-move cost and whether the drag changed the value.
fn dragged(style: ValueStyle, at: (f32, f32), up: bool) -> (u64, bool) {
    let mut app = app();
    let (h, control) = mount(&mut app, style);
    let before = app.update(|cx| control.read(cx).value());
    let position = point(px(at.0), px(at.1));
    input(
        &mut app,
        h,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    app.run_until_parked();
    let to = |i: usize| {
        let d = 2.0 + i as f32 * 2.0;
        if up {
            point(px(at.0), px(at.1 - d))
        } else {
            point(px(at.0 + d), px(at.1))
        }
    };
    let cost = per_frame(&mut app, |app, i| {
        input(
            app,
            h,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to(i),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
        )
    });
    input(
        &mut app,
        h,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: to(14),
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
    app.run_until_parked();
    let after = app.update(|cx| control.read(cx).value());
    (cost, after != before)
}

#[test]
fn a_fed_control_costs_no_more_than_the_old_knob_feed() {
    for (name, style) in ValueStyle::PRESETS {
        if style == ValueStyle::NUMBER_FIELD {
            continue;
        }
        let n = fed(style);
        eprintln!("fed {name}: {n} (ceiling {FED_KNOB})");
        assert!(
            n <= FED_KNOB,
            "fed {name}: {n} allocations per frame, ceiling {FED_KNOB}"
        );
    }
}

#[test]
fn a_host_set_control_costs_no_more_than_the_old_one() {
    for (name, style, ceiling) in [
        ("knob", ValueStyle::KNOB, SET_KNOB),
        ("slider", ValueStyle::SLIDER, SET_SLIDER),
        (
            "fader",
            ValueStyle {
                length: Some(120.),
                ..ValueStyle::FADER
            },
            SET_SLIDER,
        ),
    ] {
        let n = set(style);
        eprintln!("set {name}: {n} (ceiling {ceiling})");
        assert!(
            n <= ceiling,
            "set {name}: {n} allocations per frame, ceiling {ceiling}"
        );
    }
}

#[test]
fn a_dragged_control_costs_no_more_than_the_old_one() {
    // Each control fills the 160 px column 10 px in from the top left: the slider's track
    // spans it, the fader's track (24 x 120 px) is centred in it. The knob's press lands on
    // its root as in the baseline probe (a relative drag starts anywhere on it).
    for (name, style, at, up, ceiling) in [
        ("knob", ValueStyle::KNOB, (30., 30.), true, DRAG_KNOB),
        ("slider", ValueStyle::SLIDER, (60., 22.), false, DRAG_SLIDER),
        (
            "fader",
            ValueStyle {
                length: Some(120.),
                ..ValueStyle::FADER
            },
            (90., 100.),
            true,
            DRAG_SLIDER,
        ),
        (
            "field",
            ValueStyle::NUMBER_FIELD,
            (30., 20.),
            false,
            DRAG_KNOB,
        ),
    ] {
        let (n, moved) = dragged(style, at, up);
        eprintln!("drag {name}: {n} (ceiling {ceiling})");
        assert!(moved, "the {name} drag reached the control");
        assert!(
            n <= ceiling,
            "drag {name}: {n} allocations per frame, ceiling {ceiling}"
        );
    }
}
