//! An unchanged active drag does not rule out retained reuse or splicing,
//! yet drag-over styles, drop targets and the drag preview keep working
//! through frames that reuse or splice the views around them.

use std::cell::Cell;
use std::rc::Rc;

use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    Background, Context, Entity, Hsla, MouseButton, Pixels, Point, Render, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use guiraffe_test::render::RenderCounter;

struct Preview;

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Wide enough to stay on screen whatever the grab offset.
        div().size(px(100.)).bg(Hsla::blue())
    }
}

struct Leaf {
    renders: RenderCounter,
}

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().size(px(20.))
    }
}

/// A drop target whose drag-over style widens it.
fn zone(dropped: Rc<Cell<u32>>) -> impl IntoElement {
    div()
        .id("zone")
        .size(px(60.))
        .bg(Hsla::red())
        .drag_over::<u8>(|style, _, _, _| style.bg(Hsla::green()))
        .on_drop::<u8>(move |value, _, _| dropped.set(dropped.get() + u32::from(*value)))
}

/// The drop target in a view of its own, reused while a sibling re-renders.
struct Zone {
    dropped: Rc<Cell<u32>>,
    renders: RenderCounter,
}

impl Render for Zone {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().child(zone(self.dropped.clone()))
    }
}

struct Root {
    leaf: Entity<Leaf>,
    zone: Option<Entity<Zone>>,
    dropped: Rc<Cell<u32>>,
    renders: RenderCounter,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size(px(300.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("handle")
                    .size(px(40.))
                    .on_drag(3_u8, |_, _, _, cx| cx.new(|_| Preview)),
            )
            .child(self.leaf.clone())
            .map(|this| match &self.zone {
                Some(zone) => this.child(zone.clone()),
                None => this.child(zone(self.dropped.clone())),
            })
    }
}

struct Scene<'a> {
    leaf: Entity<Leaf>,
    root_renders: RenderCounter,
    zone_renders: RenderCounter,
    dropped: Rc<Cell<u32>>,
    cx: &'a mut VisualTestContext,
}

/// Opens the scene, the drop target inline in the root (spliced path) or
/// in a view of its own (reused path).
fn open(cx: &mut TestAppContext, own_view: bool) -> Scene<'_> {
    cx.update(guiraffe_components::kit::init);
    let dropped = Rc::new(Cell::new(0));
    let root_renders = RenderCounter::new();
    let zone_renders = RenderCounter::new();
    let leaf = cx.new(|_| Leaf {
        renders: RenderCounter::new(),
    });
    let zone = own_view.then(|| {
        cx.new(|_| Zone {
            dropped: dropped.clone(),
            renders: zone_renders.clone(),
        })
    });
    let (_, vcx) = cx.add_window_view({
        let (leaf, dropped, renders) = (leaf.clone(), dropped.clone(), root_renders.clone());
        move |_, _| Root {
            leaf,
            zone,
            dropped,
            renders,
        }
    });
    vcx.run_until_parked();
    draw(vcx);
    draw(vcx);
    Scene {
        leaf,
        root_renders,
        zone_renders,
        dropped,
        cx: vcx,
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn notify_leaf(scene: &mut Scene<'_>) {
    let leaf = scene.leaf.clone();
    scene
        .cx
        .update(|_, cx| leaf.update(cx, |_, cx| cx.notify()));
    draw(scene.cx);
}

fn move_to(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    draw(cx);
}

/// Whether the last frame painted a quad filled with `color`.
fn painted(cx: &mut VisualTestContext, color: Hsla) -> bool {
    let want = format!("{:?}", Background::from(color));
    cx.update(|window, _| window.painted_quads())
        .iter()
        .any(|quad| format!("{:?}", quad.background) == want)
}

/// Whether the drop target painted its drag-over fill (else its own).
fn drag_over(cx: &mut VisualTestContext) -> bool {
    let over = painted(cx, Hsla::green());
    assert_ne!(over, painted(cx, Hsla::red()), "exactly one zone fill");
    over
}

fn preview(cx: &mut VisualTestContext) -> bool {
    painted(cx, Hsla::blue())
}

fn start_drag(cx: &mut VisualTestContext) {
    let from = point(px(20.), px(20.));
    cx.simulate_mouse_move(from, None, Default::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
    move_to(cx, from + point(px(20.), px(6.)));
    assert!(cx.update(|_, cx| cx.has_active_drag()));
}

/// The zone sits below the 40px handle and the 20px leaf.
const OVER_ZONE: Point<Pixels> = Point {
    x: px(30.),
    y: px(90.),
};
const OFF_ZONE: Point<Pixels> = Point {
    x: px(250.),
    y: px(250.),
};

fn drag_over_drop_and_preview_survive_reuse(cx: &mut TestAppContext, own_view: bool) {
    let mut scene = open(cx, own_view);
    start_drag(scene.cx);
    assert!(!drag_over(scene.cx));
    assert!(preview(scene.cx));

    move_to(scene.cx, OVER_ZONE);
    assert!(drag_over(scene.cx), "drag-over style applies");

    // A frame that only notifies a sibling leaf: the root is spliced (and
    // the zone's view reused), keeping the drag-over style and the preview.
    let (root, zone) = (scene.root_renders.get(), scene.zone_renders.get());
    notify_leaf(&mut scene);
    assert_eq!(scene.root_renders.get(), root, "root spliced during drag");
    assert_eq!(scene.zone_renders.get(), zone, "zone reused during drag");
    assert!(drag_over(scene.cx), "drag-over kept");
    assert!(preview(scene.cx), "preview drawn");

    // Pointer moves still restyle the drop target.
    move_to(scene.cx, OFF_ZONE);
    assert!(!drag_over(scene.cx), "drag-over cleared");
    notify_leaf(&mut scene);
    assert!(!drag_over(scene.cx));
    move_to(scene.cx, OVER_ZONE);
    assert!(drag_over(scene.cx));
    notify_leaf(&mut scene);

    // The drop listener survives the reused frame.
    scene
        .cx
        .simulate_mouse_up(OVER_ZONE, MouseButton::Left, Default::default());
    draw(scene.cx);
    assert_eq!(scene.dropped.get(), 3, "dropped onto the zone");
    assert!(!scene.cx.update(|_, cx| cx.has_active_drag()));
    assert!(!drag_over(scene.cx), "drag-over cleared on drop");
    assert!(!preview(scene.cx), "preview gone");
}

#[guiraffe_gpui::test]
fn a_drop_target_in_a_spliced_ancestor_works_during_a_drag(cx: &mut TestAppContext) {
    drag_over_drop_and_preview_survive_reuse(cx, false);
}

#[guiraffe_gpui::test]
fn a_drop_target_in_a_reused_view_works_during_a_drag(cx: &mut TestAppContext) {
    drag_over_drop_and_preview_survive_reuse(cx, true);
}
