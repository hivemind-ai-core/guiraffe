//! Turned text (`Text::rotate`) in a real window: its box is the turned size, truncation
//! shrinks it along the turned axis, and pointer hits follow the turned box.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::{cell::Cell, rc::Rc};

use guiraffe_gpui::{
    Context, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    StatefulInteractiveElement, Styled, TestAppContext, Window, div, point, px,
};
use guiraffe_components::{QuarterTurn, Text};

const LONG: &str = "Multiband Compressor";

struct Scene {
    clicks: Rc<Cell<usize>>,
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        div()
            .flex()
            .items_start()
            .gap(px(20.))
            .child(
                div()
                    .debug_selector(|| "upright".into())
                    .child(Text::new(LONG)),
            )
            .child(
                div()
                    .id("ccw")
                    .debug_selector(|| "ccw".into())
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                    .child(Text::new(LONG).rotate(QuarterTurn::Ccw)),
            )
            .child(
                div()
                    .debug_selector(|| "cw".into())
                    .child(Text::new(LONG).rotate(QuarterTurn::Cw)),
            )
            .child(
                div().debug_selector(|| "cut".into()).child(
                    Text::new(LONG)
                        .rotate(QuarterTurn::Ccw)
                        .truncate(true)
                        .h(px(40.)),
                ),
            )
    }
}

fn mount(cx: &mut TestAppContext) -> (Rc<Cell<usize>>, &mut guiraffe_gpui::VisualTestContext) {
    cx.update(guiraffe_components::init);
    let clicks = Rc::new(Cell::new(0));
    let scene_clicks = clicks.clone();
    let (_view, vcx) = cx.add_window_view(move |_, _| Scene {
        clicks: scene_clicks,
    });
    vcx.run_until_parked();
    (clicks, vcx)
}

#[guiraffe_gpui::test]
fn a_turned_line_takes_the_turned_size(cx: &mut TestAppContext) {
    let (_, vcx) = mount(cx);
    let upright = vcx.debug_bounds("upright").unwrap();
    for name in ["ccw", "cw"] {
        let turned = vcx.debug_bounds(name).unwrap();
        assert_eq!(
            turned.size.width, upright.size.height,
            "{name}: as wide as the line is high"
        );
        assert!(
            (f32::from(turned.size.height) - f32::from(upright.size.width)).abs() <= 1.,
            "{name}: as tall as the line is long: {turned:?} vs {upright:?}"
        );
        assert!(turned.size.height > turned.size.width * 3.);
    }
}

#[guiraffe_gpui::test]
fn a_truncated_turned_line_shrinks_along_the_turned_axis(cx: &mut TestAppContext) {
    let (_, vcx) = mount(cx);
    let upright = vcx.debug_bounds("upright").unwrap();
    let cut = vcx.debug_bounds("cut").unwrap();
    assert_eq!(cut.size.height, px(40.));
    assert_eq!(cut.size.width, upright.size.height, "the line height stays");
}

#[guiraffe_gpui::test]
fn pointer_hits_follow_the_turned_box(cx: &mut TestAppContext) {
    let (clicks, vcx) = mount(cx);
    let turned = vcx.debug_bounds("ccw").unwrap();
    // Near the bottom of the turned box: outside the unturned box, which is only a line high.
    let inside = turned.origin + point(turned.size.width / 2., turned.size.height - px(3.));
    assert!(inside.y - turned.origin.y > turned.size.width);
    vcx.simulate_click(inside, Modifiers::none());
    assert_eq!(clicks.get(), 1, "a click low in the turned box hits it");
    // Right of the turned box, where the unturned line would run.
    let beside = turned.origin + point(turned.size.width + px(8.), px(3.));
    vcx.simulate_click(beside, Modifiers::none());
    assert_eq!(
        clicks.get(),
        1,
        "a click where the unturned line would be misses"
    );
}

// GPUI's own module tests can't run in this workspace (its test target needs unvendored
// assets), so the public mapping is checked here too.
#[test]
fn quarter_turns_map_the_unturned_box_onto_the_turned_box() {
    use guiraffe_gpui::{Bounds, size};
    let turned = Bounds::new(point(px(10.), px(20.)), size(px(16.), px(100.)));
    let u = QuarterTurn::Ccw.unturned(turned);
    assert_eq!(u.size, size(px(100.), px(16.)));
    // Ccw reads bottom to top, letter tops facing left.
    assert_eq!(
        QuarterTurn::Ccw.map_point(turned, u.origin),
        point(px(10.), px(120.))
    );
    assert_eq!(
        QuarterTurn::Ccw.map_point(turned, u.origin + point(px(30.), px(16.))),
        point(px(26.), px(90.))
    );
    // Cw reads top to bottom, letter tops facing right.
    assert_eq!(
        QuarterTurn::Cw.map_point(turned, u.origin),
        point(px(26.), px(20.))
    );
    for turn in [QuarterTurn::Ccw, QuarterTurn::Cw] {
        assert_eq!(turn.map_bounds(turned, turn.unturned(turned)), turned);
        let p = point(px(57.5), px(31.25));
        assert_eq!(turn.unmap_point(turned, turn.map_point(turned, p)), p);
    }
}
