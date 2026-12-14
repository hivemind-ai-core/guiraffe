//! Reuse diagnostics (#295): a window armed with `capture_reuse_rejections`
//! reports, for each retained view it built, the first predicate that ruled
//! out drawing it from last frame or splicing it.

use gpui_kit::prelude::*;
use gpui_kit::{
    ChangedDependency, Context, ContextChange, Entity, EntityId, Hsla, MouseButton, Render,
    ReusePhase, ReuseRejection, ReuseRejectionRecord, TestAppContext, VisualTestContext, Window,
    div, point, px,
};
use guiraffe_test::render::RenderCounter;

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Leaf {
    renders: RenderCounter,
    hover: bool,
}

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .id("leaf")
            .size_full()
            .bg(Hsla::red())
            .when(self.hover, |this| {
                this.hover(|style| style.bg(Hsla::green()))
            })
    }
}

struct Data {
    value: u32,
}

#[derive(Default, Clone, Copy)]
struct Reads {
    pointer: bool,
    hover: bool,
    drag: bool,
    leaf_hover: bool,
}

struct Root {
    leaf: Entity<Leaf>,
    data: Entity<Data>,
    reads: Reads,
    width: f32,
    renders: RenderCounter,
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        if self.reads.pointer {
            let _ = window.mouse_position();
        }
        let value = self.data.read(cx).value;
        div()
            .id("root")
            .size(px(300.))
            .when(self.reads.hover, |this| {
                this.hover(|style| style.bg(Hsla::blue()))
            })
            .child(
                div()
                    .id("handle")
                    .size(px(40.))
                    .when(self.reads.drag, |this| {
                        this.on_drag(1_u8, |_, _, _, cx| cx.new(|_| Empty))
                    }),
            )
            .child(div().w(px(self.width)).h(px(50.)).child(self.leaf.clone()))
            .child(format!("value {value}"))
    }
}

struct Scene<'a> {
    root: Entity<Root>,
    leaf: Entity<Leaf>,
    data: Entity<Data>,
    root_renders: RenderCounter,
    cx: &'a mut VisualTestContext,
}

fn open(cx: &mut TestAppContext, reads: Reads) -> Scene<'_> {
    cx.update(gpui_kit::init);
    let root_renders = RenderCounter::new();
    let leaf = cx.new(|_| Leaf {
        renders: RenderCounter::new(),
        hover: reads.leaf_hover,
    });
    let data = cx.new(|_| Data { value: 0 });
    let (root, vcx) = cx.add_window_view({
        let (leaf, data, renders) = (leaf.clone(), data.clone(), root_renders.clone());
        move |_, _| Root {
            leaf,
            data,
            reads,
            width: 100.,
            renders,
        }
    });
    let scene = Scene {
        root,
        leaf,
        data,
        root_renders,
        cx: vcx,
    };
    scene.cx.run_until_parked();
    draw(scene.cx);
    draw(scene.cx);
    scene
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn arm(cx: &mut VisualTestContext, frames: usize) {
    cx.update(|window, _| {
        window.take_reuse_rejections();
        window.capture_reuse_rejections(frames);
    });
}

fn take(cx: &mut VisualTestContext) -> Vec<ReuseRejectionRecord> {
    cx.update(|window, _| window.take_reuse_rejections())
}

fn notify<T: 'static>(cx: &mut VisualTestContext, entity: &Entity<T>) {
    cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
}

fn record_for(records: &[ReuseRejectionRecord], entity: EntityId) -> &ReuseRejectionRecord {
    let found = records.iter().find(|record| record.entity_id == entity);
    assert!(found.is_some(), "no record for {entity:?} in {records:#?}");
    let Some(record) = found else { unreachable!() };
    record
}

#[gpui_kit::test]
fn disarmed_captures_nothing(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    notify(scene.cx, &scene.root);
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    assert!(take(scene.cx).is_empty());
}

#[gpui_kit::test]
fn capture_stops_after_the_frames_armed_for(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    arm(scene.cx, 1);
    notify(scene.cx, &scene.root);
    draw(scene.cx);
    assert!(!take(scene.cx).is_empty());
    notify(scene.cx, &scene.root);
    draw(scene.cx);
    assert!(take(scene.cx).is_empty(), "only one frame was armed");
}

#[gpui_kit::test]
fn a_notified_view_reports_it(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    arm(scene.cx, 1);
    notify(scene.cx, &scene.root);
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.root.entity_id());
    assert_eq!(record.reason, ReuseRejection::Notified);
    assert_eq!(record.phase, ReusePhase::Layout);
    assert!(record.type_name.ends_with("Root"), "{}", record.type_name);
    assert!(!record.cached);
}

#[gpui_kit::test]
fn a_spliced_ancestor_reports_nothing(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    let before = scene.root_renders.get();
    arm(scene.cx, 1);
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    let records = take(scene.cx);
    assert_eq!(scene.root_renders.get(), before, "the root was spliced");
    assert!(
        records
            .iter()
            .all(|record| record.entity_id != scene.root.entity_id()),
        "{records:#?}"
    );
    // The leaf itself was notified.
    let record = record_for(&records, scene.leaf.entity_id());
    assert_eq!(record.reason, ReuseRejection::Notified);
}

#[gpui_kit::test]
fn an_ancestor_reading_the_pointer_reports_it(cx: &mut TestAppContext) {
    let scene = open(
        cx,
        Reads {
            pointer: true,
            ..Reads::default()
        },
    );
    arm(scene.cx, 4);
    scene
        .cx
        .simulate_mouse_move(point(px(200.), px(200.)), None, Default::default());
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.root.entity_id());
    assert_eq!(record.reason, ReuseRejection::OwnDependenciesChanged);
    assert_eq!(record.changed, Some(ChangedDependency::Pointer));
}

#[gpui_kit::test]
fn an_ancestor_reading_a_changed_entity_reports_it(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    arm(scene.cx, 1);
    scene.cx.update(|_, cx| {
        scene.data.update(cx, |data, cx| {
            data.value += 1;
            cx.notify();
        })
    });
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.root.entity_id());
    assert_eq!(record.reason, ReuseRejection::OwnDependenciesChanged);
    assert_eq!(
        record.changed,
        Some(ChangedDependency::Entity(scene.data.entity_id()))
    );
}

#[gpui_kit::test]
fn an_ancestor_whose_own_hover_style_changed_reports_the_interaction(cx: &mut TestAppContext) {
    let scene = open(
        cx,
        Reads {
            hover: true,
            ..Reads::default()
        },
    );
    scene
        .cx
        .simulate_mouse_move(point(px(500.), px(500.)), None, Default::default());
    draw(scene.cx);
    arm(scene.cx, 4);
    scene
        .cx
        .simulate_mouse_move(point(px(200.), px(200.)), None, Default::default());
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.root.entity_id());
    // A `.hover` style marks the subtrees it is in for a rebuild before the
    // splice's own-hover check is reached.
    assert_eq!(
        record.reason,
        ReuseRejection::InteractionInside,
        "{records:#?}"
    );
}

#[gpui_kit::test]
fn a_view_drawn_at_other_bounds_reports_it(cx: &mut TestAppContext) {
    let scene = open(cx, Reads::default());
    arm(scene.cx, 1);
    scene.cx.update(|_, cx| {
        scene.root.update(cx, |root, cx| {
            root.width = 150.;
            cx.notify();
        })
    });
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.leaf.entity_id());
    assert_eq!(
        record.reason,
        ReuseRejection::ContextChanged(ContextChange::Bounds)
    );
    assert_eq!(record.phase, ReusePhase::Prepaint);
}

fn start_drag(cx: &mut VisualTestContext) {
    let from = point(px(20.), px(20.));
    cx.simulate_mouse_move(from, None, Default::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        from + point(px(20.), px(6.)),
        Some(MouseButton::Left),
        Default::default(),
    );
    draw(cx);
    assert!(cx.update(|_, cx| cx.has_active_drag()));
}

#[gpui_kit::test]
fn an_active_drag_reports_it(cx: &mut TestAppContext) {
    let scene = open(
        cx,
        Reads {
            drag: true,
            ..Reads::default()
        },
    );
    start_drag(scene.cx);
    arm(scene.cx, 1);
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    let records = take(scene.cx);
    let record = record_for(&records, scene.root.entity_id());
    assert_eq!(record.reason, ReuseRejection::ActiveDrag);
}

/// Broader than necessary: while any GPUI drag is active, no retained view
/// is reused or spliced, so a notification of one leaf re-renders every
/// ancestor, even one that read nothing that changed.
#[gpui_kit::test]
#[ignore = "an active drag rules out all retained reuse (#295 diagnostics finding)"]
fn an_active_drag_still_splices_an_unchanged_ancestor(cx: &mut TestAppContext) {
    let scene = open(
        cx,
        Reads {
            drag: true,
            ..Reads::default()
        },
    );
    start_drag(scene.cx);
    draw(scene.cx);
    let before = scene.root_renders.get();
    notify(scene.cx, &scene.leaf);
    draw(scene.cx);
    assert_eq!(scene.root_renders.get(), before);
}

/// Hovering an element inside a nested view, whose hover style changes only
/// that view, should leave the views around it spliced, not rendered.
#[gpui_kit::test]
fn hovering_inside_a_nested_view_leaves_its_ancestor_alone(cx: &mut TestAppContext) {
    let scene = open(
        cx,
        Reads {
            leaf_hover: true,
            ..Reads::default()
        },
    );
    scene
        .cx
        .simulate_mouse_move(point(px(250.), px(250.)), None, Default::default());
    draw(scene.cx);
    let before = scene.root_renders.get();
    arm(scene.cx, 4);
    // The leaf sits below the 40px handle, 100 by 50.
    scene
        .cx
        .simulate_mouse_move(point(px(20.), px(60.)), None, Default::default());
    draw(scene.cx);
    let records = take(scene.cx);
    assert_eq!(scene.root_renders.get(), before, "{records:#?}");
}
