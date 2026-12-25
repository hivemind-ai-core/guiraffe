//! Scoped theme gates (#268): a knob's live marker inside a `theme_scope` is still patched
//! into the last frame, paints with the scope's palette, and a patched frame allocates no
//! more inside a scope than outside one.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_components::controls::{ValueControl, ValueStyle};
use guiraffe_components::mapping::ValueMap;
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_core::{Rgb, ThemePatch, theme_scope};
use guiraffe_gpui::{
    AnyWindowHandle, AppContext, Background, Context, Entity, HeadlessAppContext, IntoElement,
    ParentElement, Render, Styled, Window, div, px, size,
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const TEXT: Rgb = Rgb::hex(0x12ab34);
const FACE: ThemePatch = ThemePatch::new()
    .background(Rgb::hex(0x141414))
    .text(TEXT)
    .accent(Rgb::hex(0xe03131));

struct Root {
    knob: Entity<ValueControl>,
    scoped: bool,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let face = div().p(px(20.)).w(px(100.)).child(self.knob.clone());
        if self.scoped {
            theme_scope(FACE, face).into_any_element()
        } else {
            face.into_any_element()
        }
    }
}

struct Run {
    patched: u64,
    /// Allocations of each measured frame.
    allocations: Vec<u64>,
    /// Whether the marker dot was painted in the scope's text colour.
    dot_in_scope_text: bool,
}

fn run(scoped: bool) -> Run {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_components::init);
    let mut cell: Option<LiveCell<Option<f64>>> = None;
    let handle = app
        .open_window(size(px(200.), px(200.)), |window, cx| {
            let knob = ValueControl::new()
                .mapping(ValueMap::new(0.0, 1.0))
                .value(0.5)
                .style(ValueStyle {
                    compact: true,
                    ..ValueStyle::KNOB
                })
                .build(window, cx);
            cell = Some(knob.update(cx, |k, cx| k.live_cell(cx)));
            cx.new(|_| Root { knob, scoped })
        })
        .expect("window");
    let cell = cell.expect("live cell");
    let any: AnyWindowHandle = handle.into();
    let draw = |app: &mut HeadlessAppContext| {
        any.update(app, |_, window, cx| {
            LivePublisher::publish(cx);
            window.run_frame_observers(cx);
            window.draw(cx).clear(cx);
            window.frame_patch_stats().patched
        })
        .expect("frame")
    };
    app.run_until_parked();
    for i in 0..10 {
        cell.set(Some(i as f64 / 20.0));
        draw(&mut app);
    }
    let before = draw(&mut app);
    let mut allocations = Vec::new();
    for i in 0..20 {
        cell.set(Some(0.5 + i as f64 / 50.0));
        let (_, counts) = count_allocations(|| draw(&mut app)).expect("count");
        allocations.push(counts.allocations);
    }
    let after = draw(&mut app);
    let dot = Background::from(TEXT.to_hsla());
    let dot_in_scope_text = any
        .update(&mut app, |_, window, _| {
            window.painted_quads().iter().any(|q| q.background == dot)
        })
        .expect("quads");
    Run {
        patched: after - before,
        allocations,
        dot_in_scope_text,
    }
}

#[test]
fn a_live_marker_inside_a_scope_is_patched_with_the_scope_palette() {
    let plain = run(false);
    let scoped = run(true);
    println!(
        "patched frames: plain {} scoped {}; allocations per frame: plain {:?} scoped {:?}",
        plain.patched, scoped.patched, plain.allocations, scoped.allocations
    );
    assert!(plain.patched > 0, "the harness patches the marker");
    assert_eq!(
        scoped.patched, plain.patched,
        "the marker is patched inside the scope as outside it"
    );
    assert!(
        scoped.dot_in_scope_text,
        "the patched dot has the scope's text colour"
    );
    assert!(!plain.dot_in_scope_text);
    let steady = |r: &Run| {
        r.allocations[r.allocations.len() / 2..]
            .iter()
            .copied()
            .max()
    };
    assert!(
        steady(&scoped) <= steady(&plain),
        "a scope adds no allocation per frame: {:?} vs {:?}",
        scoped.allocations,
        plain.allocations
    );
}
