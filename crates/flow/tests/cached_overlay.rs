//! A cached control in a scrolling panel beside a flow viewport (#153).
use guiraffe_components::controls::ValueControl;
use guiraffe_flow::{
    FlowCanvas, FlowOptions, FlowState,
    core::{Graph, Node, Point},
};
use guiraffe_gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, TestAppContext, Window,
    canvas, div, px,
};
use guiraffe_test::alloc::{CountingAllocator, count_allocations};
use std::{cell::Cell, rc::Rc};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Layer {
    builds: Rc<Cell<usize>>,
    paints: Rc<Cell<usize>>,
    cables: usize,
}
impl Render for Layer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        let paints = self.paints.clone();
        let n = self.cables;
        div()
            .size_full()
            .child(canvas(|_, _, _| (), move |_, _, _, _| paints.set(paints.get() + 1)).size_full())
            .children((0..n).map(|i| {
                div()
                    .absolute()
                    .top(px(i as f32))
                    .w(px(100.))
                    .h(px(1.))
                    .bg(guiraffe_gpui::black())
            }))
    }
}
struct Page {
    flow: Entity<FlowState>,
    first: Entity<ValueControl>,
    knob: Entity<ValueControl>,
    overlay: Entity<Layer>,
    scroll: ScrollHandle,
}
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .id("panel")
                    .w(px(200.))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        self.first
                            .clone()
                            .cached(StyleRefinement::default().size(px(48.))),
                    )
                    .child(
                        self.knob
                            .clone()
                            .cached(StyleRefinement::default().size(px(48.))),
                    ),
            )
            .child(div().flex_1().h_full().child(FlowCanvas::new(&self.flow)))
            .child(
                self.overlay
                    .clone()
                    .cached(StyleRefinement::default().absolute().size_full()),
            )
    }
}

fn measure(cx: &mut TestAppContext, cables: usize) -> u64 {
    let builds = Rc::new(Cell::new(0));
    let paints = Rc::new(Cell::new(0));
    let (page, vcx) = cx.add_window_view(|window, cx| Page {
        flow: cx.new(|cx| {
            FlowState::new(
                Graph::from_parts(
                    [
                        Node::new(1, "Source", Point::new(80., 120.)),
                        Node::new(2, "Target", Point::new(320., 200.)),
                    ],
                    [],
                )
                .expect("graph"),
                cx,
            )
            .expect("flow")
            .options(FlowOptions {
                toolbar: false,
                minimap: false,
                controls: false,
                ..Default::default()
            })
        }),
        first: ValueControl::new().build(window, cx),
        knob: ValueControl::new().build(window, cx),
        overlay: cx.new(|_| Layer {
            builds: builds.clone(),
            paints: paints.clone(),
            cables,
        }),
        scroll: ScrollHandle::new(),
    });
    vcx.run_until_parked();
    let knob = vcx.update(|_, cx| page.read(cx).knob.clone());
    let frame = |cx: &mut guiraffe_gpui::VisualTestContext| {
        count_allocations(|| {
            cx.update(|_, cx| knob.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
        })
        .1
        .allocations
    };
    frame(vcx);
    frame(vcx);
    let before = (
        builds.get(),
        paints.get(),
        vcx.update(|w, _| w.frame_patch_stats().patched),
    );
    let ids = |cx: &mut guiraffe_gpui::VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_scene()
                .paths
                .iter()
                .map(|p| p.id.0)
                .collect::<Vec<_>>()
        })
    };
    let original_ids = ids(vcx);
    assert!(original_ids.len() >= 4);
    let allocations = frame(vcx);
    assert_eq!(ids(vcx), original_ids);
    let after = (
        builds.get(),
        paints.get(),
        vcx.update(|w, _| w.frame_patch_stats().patched),
    );
    vcx.update(|_, cx| page.update(cx, |_, cx| cx.notify()));
    vcx.run_until_parked();
    assert_eq!(after, (before.0, before.1, before.2 + 1));
    assert_eq!((builds.get(), paints.get()), (before.0, before.1));
    allocations
}
#[guiraffe_gpui::test]
fn an_unmoved_overlay_costs_nothing_when_a_control_changes(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    assert_eq!(measure(cx, 1), measure(cx, 40));
}
