use crate::{FlowError, FlowViewport as Flow, Graph, Node, NodeRenderer, Viewport, WorldPoint};
use guiraffe_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Entity, IntoElement, ParentElement, ScrollDelta,
    Window, WindowOptions, div, point, px,
};
use guiraffe_gpui::{TestAppContext, test::TestWindowExt};
use std::{cell::Cell, rc::Rc};
fn fixture() -> Graph {
    Graph::from_parts(
        [
            Node::new(1, "Source", WorldPoint::new(80., 120.)),
            Node::new(2, "Target", WorldPoint::new(480., 120.)),
        ],
        [],
    )
    .expect("fixture")
}
#[guiraffe_gpui::test]
fn canvas_mounts_and_controls_change_viewport(cx: &mut TestAppContext) {
    let (window, view) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
            })
        })
        .expect("window")
    });
    window
        .update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.find("flow");
            window.click("flow-zoom-in", cx);
        })
        .expect("update");
    assert!(view.read_with(cx, |v, _| v.viewport().zoom) > 1.);
    window
        .update(cx, |_, window, cx| window.click("flow-fit", cx))
        .expect("fit");
    assert!(view.read_with(cx, |v, _| v.viewport().valid()));
}
pub(super) fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Flow>) {
    let result = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
            })
        })
        .expect("window")
    });
    result
        .0
        .update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
        })
        .expect("frame");
    result
}
#[guiraffe_gpui::test]
fn real_pointer_drag_snaps_and_keyboard_undo_redo(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    w.update(cx, |_, w, cx| {
        let bounds = w.find(("flow-node", 1u64)).bounds();
        let from = bounds.center();
        w.drag(from, from + point(px(60.), px(40.)), cx);
    })
    .expect("drag");
    assert_eq!(
        v.read_with(cx, |v, _| v.graph().nodes[&1].pos),
        WorldPoint::new(140., 160.)
    );
    w.update(cx, |_, w, cx| w.press("ctrl-z", cx))
        .expect("undo");
    assert_eq!(
        v.read_with(cx, |v, _| v.graph().nodes[&1].pos),
        WorldPoint::new(80., 120.)
    );
    w.update(cx, |_, w, cx| w.press("ctrl-shift-z", cx))
        .expect("redo");
    assert_eq!(
        v.read_with(cx, |v, _| v.graph().nodes[&1].pos),
        WorldPoint::new(140., 160.)
    );
}
#[guiraffe_gpui::test]
fn real_handle_drag_creates_edge_and_duplicate_emits_error(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    for _ in 0..2 {
        w.update(cx, |_, w, cx| {
            w.drag(point(px(240.), px(156.)), point(px(480.), px(156.)), cx)
        })
        .expect("connect");
    }
    assert_eq!(v.read_with(cx, |v, _| v.graph().edges.len()), 1);
    assert_eq!(
        v.read_with(cx, |v, _| v.last_error().cloned()),
        Some(FlowError::DuplicateConnection)
    );
}
#[guiraffe_gpui::test]
fn keyboard_selection_delete_and_controls_restore_document(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    w.update(cx, |_, w, cx| {
        w.click(("flow-node", 1u64), cx);
        w.press("ctrl-a", cx);
        w.press("delete", cx);
    })
    .expect("delete");
    assert!(v.read_with(cx, |v, _| v.graph().nodes.is_empty()));
    w.update(cx, |_, w, cx| w.click("flow-undo", cx))
        .expect("undo");
    assert_eq!(v.read_with(cx, |v, _| v.graph().nodes.len()), 2);
}
#[guiraffe_gpui::test]
fn wheel_pans_and_keyboard_zoom_preserves_center(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    w.update(cx, |_, w, cx| {
        w.click_at("flow", point(px(30.), px(400.)), cx);
        w.scroll("flow", ScrollDelta::Pixels(point(px(20.), px(-30.))), cx);
    })
    .expect("wheel");
    assert_eq!(
        v.read_with(cx, |v, _| v.viewport().pan),
        WorldPoint::new(20., -30.)
    );
    let before = v.read_with(cx, |v, _| v.viewport().world(v.size() * 0.5));
    w.update(cx, |_, w, cx| w.press("=", cx)).expect("zoom");
    let after = v.read_with(cx, |v, _| v.viewport().world(v.size() * 0.5));
    assert!(before.distance(after) < 0.001);
}
#[guiraffe_gpui::test]
fn culling_unmounts_distant_nodes_and_custom_renderer_is_called(cx: &mut TestAppContext) {
    struct Renderer(Rc<Cell<usize>>);
    impl NodeRenderer for Renderer {
        fn render(&self, _: &Node, _: f32, _: &mut Window, _: &mut App) -> AnyElement {
            self.0.set(self.0.get() + 1);
            div().child("custom").into_any_element()
        }
    }
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let (w, v) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
                    .node_renderer(Renderer(observed))
            })
        })
        .expect("window")
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
        w.find(("flow-node", 1u64));
    })
    .expect("frame");
    assert!(count.get() > 0);
    v.update(cx, |v, cx| {
        v.set_viewport(
            Viewport {
                pan: WorldPoint::new(-10000., -10000.),
                zoom: 1.,
            },
            cx,
        )
        .expect("camera")
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("flow-node", 1u64)).is_none());
    })
    .expect("cull");
}
#[guiraffe_gpui::test]
fn native_pinch_preserves_world_point_under_pointer(cx: &mut TestAppContext) {
    use guiraffe_gpui::{InputEvent, PinchEvent};
    let (w, v) = open(cx);
    let at = WorldPoint::new(330., 270.);
    let before = v.read_with(cx, |v, _| v.viewport().world(at));
    w.update(cx, |_, w, cx| {
        w.dispatch_event(
            PinchEvent {
                position: point(px(at.x), px(at.y)),
                delta: 0.3,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        w.render_frame(cx);
    })
    .expect("pinch");
    assert!(
        v.read_with(cx, |v, _| v.viewport().world(at))
            .distance(before)
            < 0.001
    );
    assert!(v.read_with(cx, |v, _| v.viewport().zoom) > 1.);
}
#[guiraffe_gpui::test]
fn pan_updates_observed_node_bounds(cx: &mut TestAppContext) {
    struct Renderer(Rc<Cell<usize>>);
    impl NodeRenderer for Renderer {
        fn render(&self, _: &Node, _: f32, _: &mut Window, _: &mut App) -> AnyElement {
            self.0.set(self.0.get() + 1);
            div().child("retained").into_any_element()
        }
    }
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let (w, v) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
                    .node_renderer(Renderer(observed))
            })
        })
        .expect("window")
    });
    let before = w
        .update(cx, |_, w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
            w.find(("flow-node", 1u64)).bounds().origin
        })
        .expect("frame");
    v.update(cx, |v, cx| {
        v.set_viewport(
            Viewport {
                pan: WorldPoint::new(10., 20.),
                zoom: 1.,
            },
            cx,
        )
        .expect("camera")
    });
    let after = w
        .update(cx, |_, w, cx| {
            w.render_frame(cx);
            w.find(("flow-node", 1u64)).bounds().origin
        })
        .expect("pan");
    assert!(count.get() > 0);
    assert_eq!(after, before + point(px(10.), px(20.)));
}

#[guiraffe_gpui::test]
fn review_1_render_tolerates_deleted_drag_nodes(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.interaction
            .press(WorldPoint::new(110., 150.), false, false);
        v.interaction.motion(WorldPoint::new(150., 170.));
        v.interaction.editor.delete_selected().expect("delete");
        cx.notify();
    });
    w.update(cx, |_, w, cx| w.render_frame(cx)).expect("render");
}
#[guiraffe_gpui::test]
fn review_16_empty_minimap_and_extreme_pinch_remain_valid(cx: &mut TestAppContext) {
    use guiraffe_gpui::{InputEvent, PinchEvent};
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.edit(
            |g| {
                g.nodes.clear();
                g.edges.clear();
                Ok(())
            },
            cx,
        )
        .expect("empty");
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let p = w.find("flow").bounds().bottom_right() - point(px(100.), px(80.));
        w.click_at("flow", p, cx);
        for delta in [-1., -2., f32::NAN, 10000.] {
            w.dispatch_event(
                PinchEvent {
                    position: point(px(200.), px(200.)),
                    delta,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        }
    })
    .expect("events");
    assert!(v.read_with(cx, |v, _| v.viewport().valid()));
}

#[guiraffe_gpui::test]
fn review_1_toolbar_delete_cancels_drag(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.interaction
            .press(WorldPoint::new(110., 150.), false, false);
        cx.notify();
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let center = w.find("flow-delete").bounds().center();
        v.update(cx, |v, _| {
            if let Some(crate::Gesture::Move { start, .. }) = &mut v.interaction.gesture {
                *start = WorldPoint::new(center.x.as_f32(), center.y.as_f32());
            }
        });
        w.click("flow-delete", cx);
        w.render_frame(cx);
    })
    .expect("toolbar delete");
    assert!(v.read_with(cx, |v, _| v.interaction.gesture.is_none()));
    assert!(!v.read_with(cx, |v, _| v.graph().nodes.contains_key(&1)));
}
#[guiraffe_gpui::test]
fn review_8_real_edge_click_and_keyboard_delete(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.edit(
            |g| {
                g.edges.insert(1, crate::core::Edge::new(1, 1, 2));
                Ok(())
            },
            cx,
        )
        .expect("edge");
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.click_at("flow", point(px(360.), px(156.)), cx);
        w.press("delete", cx);
    })
    .expect("delete");
    assert!(v.read_with(cx, |v, _| v.graph().edges.is_empty()));
    assert_eq!(v.read_with(cx, |v, _| v.graph().nodes.len()), 2);
}
#[guiraffe_gpui::test]
fn review_3_child_paints_and_picks_above_higher_id_parent(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.edit(
            |g| {
                let parent = g.nodes.get_mut(&2).expect("parent");
                parent.pos = WorldPoint::new(60., 100.);
                parent.size = WorldPoint::new(400., 300.);
                g.nodes.get_mut(&1).expect("child").parent = Some(2);
                Ok(())
            },
            cx,
        )
        .expect("parent");
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.click_at("flow", point(px(120.), px(150.)), cx);
    })
    .expect("pick");
    assert!(v.read_with(cx, |v, _| v.interaction.editor.is_selected(1)));
    assert!(!v.read_with(cx, |v, _| v.interaction.editor.is_selected(2)));
    assert_eq!(v.read_with(cx, |v, _| v.ordered_ids.clone()), vec![2, 1]);
}
#[guiraffe_gpui::test]
fn review_12_retained_node_and_edge_buffer_survive_camera_frame(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    let before = v.read_with(cx, |v, cx| {
        (
            v.nodes[&1].read(cx).revision,
            v.meshes.borrow().edge_buffer.as_ptr(),
        )
    });
    v.update(cx, |v, cx| {
        v.set_viewport(
            Viewport {
                pan: WorldPoint::new(10., 10.),
                zoom: 1.,
            },
            cx,
        )
        .expect("pan");
    });
    w.update(cx, |_, w, cx| w.render_frame(cx)).expect("frame");
    let after = v.read_with(cx, |v, cx| {
        (
            v.nodes[&1].read(cx).revision,
            v.meshes.borrow().edge_buffer.as_ptr(),
        )
    });
    assert_eq!(before, after);
}
#[guiraffe_gpui::test]
fn review_16_control_wheel_clamps_extreme_deltas(cx: &mut TestAppContext) {
    use guiraffe_gpui::{InputEvent, Modifiers, ScrollEvent};
    let (w, v) = open(cx);
    for (delta, expected) in [
        (100000., Viewport::MAX_ZOOM),
        (-100000., Viewport::MIN_ZOOM),
    ] {
        w.update(cx, |_, w, cx| {
            w.dispatch_event(
                ScrollEvent {
                    position: point(px(300.), px(300.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                    modifiers: Modifiers {
                        control: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("wheel");
        assert_eq!(v.read_with(cx, |v, _| v.viewport().zoom), expected);
    }
}

#[guiraffe_gpui::test]
fn review_12_unrelated_node_edit_does_not_render_retained_node(cx: &mut TestAppContext) {
    struct Renderer(Rc<Cell<usize>>);
    impl NodeRenderer for Renderer {
        fn render(&self, node: &Node, _: f32, _: &mut Window, _: &mut App) -> AnyElement {
            if node.id == 1 {
                self.0.set(self.0.get() + 1);
            }
            div().child("counted").into_any_element()
        }
    }
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let (w, v) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
                    .node_renderer(Renderer(observed))
            })
        })
        .expect("window")
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    })
    .expect("initial frames");
    let before = count.get();
    assert!(before > 0);
    v.update(cx, |v, cx| {
        v.edit(
            |g| {
                g.nodes.get_mut(&2).expect("node").data = "changed target".into();
                Ok(())
            },
            cx,
        )
        .expect("edit");
    });
    // render_frame deliberately refreshes every view; draw tests normal dirty-view caching.
    w.update(cx, |_, w, cx| w.draw(cx).clear(cx))
        .expect("frame");
    assert_eq!(count.get(), before);
}

#[guiraffe_gpui::test]
fn review_16_real_self_loop_with_allow_self(cx: &mut TestAppContext) {
    let (w, v) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(fixture(), cx)
                    .expect("flow")
                    .options(crate::FlowOptions {
                        fit_on_init: false,
                        ..Default::default()
                    })
                    .connection_policy(crate::core::ConnectionPolicy {
                        allow_self: true,
                        ..Default::default()
                    })
            })
        })
        .expect("window")
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
        w.drag(point(px(240.), px(156.)), point(px(80.), px(156.)), cx);
    })
    .expect("self connect");
    assert_eq!(v.read_with(cx, |v, _| v.graph().edges.len()), 1);
    assert_eq!(
        v.read_with(cx, |v, _| {
            let e = v.graph().edges.values().next().expect("edge");
            (e.source.node, e.target.node)
        }),
        (1, 1)
    );
}
#[guiraffe_gpui::test]
fn review_2_real_parent_drag_moves_child_once(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        v.edit(
            |g| {
                let parent = g.nodes.get_mut(&2).expect("parent");
                parent.pos = WorldPoint::new(60., 100.);
                parent.size = WorldPoint::new(400., 300.);
                g.nodes.get_mut(&1).expect("child").parent = Some(2);
                Ok(())
            },
            cx,
        )
        .expect("parent");
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.drag(point(px(400.), px(300.)), point(px(440.), px(320.)), cx);
    })
    .expect("drag");
    assert_eq!(
        v.read_with(cx, |v, _| v.graph().nodes[&1].pos),
        WorldPoint::new(120., 140.)
    );
    assert_eq!(
        v.read_with(cx, |v, _| v.graph().nodes[&2].pos),
        WorldPoint::new(100., 120.)
    );
}

#[guiraffe_gpui::test]
fn review2_1_noop_edit_and_idle_release_emit_no_events_or_notify(cx: &mut TestAppContext) {
    let (w, v) = open(cx);
    let events = Rc::new(Cell::new(0));
    let n = events.clone();
    let _events =
        cx.update(|cx| cx.subscribe(&v, move |_, _: &crate::FlowEvent, _| n.set(n.get() + 1)));
    let notifies = Rc::new(Cell::new(0));
    let n = notifies.clone();
    let _notifies = cx.update(|cx| cx.observe(&v, move |_, _| n.set(n.get() + 1)));
    v.update(cx, |v, cx| {
        assert!(!v.edit(|_| Ok(()), cx).expect("noop"));
    });
    w.update(cx, |_, w, cx| w.draw(cx).clear(cx)).expect("draw");
    assert_eq!(events.get(), 0);
    assert_eq!(notifies.get(), 0);
}
#[guiraffe_gpui::test]
fn review2_first_layout_fits_all_nodes(cx: &mut TestAppContext) {
    let graph = Graph::from_parts(
        [
            Node::new(1, "left", WorldPoint::new(-500., 0.)),
            Node::new(2, "right", WorldPoint::new(3000., 0.)),
        ],
        [],
    )
    .expect("graph");
    let (w, v) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| Flow::new(graph, cx).expect("flow"))
        })
        .expect("window")
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
        w.render_frame(cx);
    })
    .expect("layout");
    assert!(v.read_with(cx, |v, _| {
        v.graph().nodes.values().all(|n| {
            v.viewport().visible(v.size()).contains(n.pos)
                && v.viewport().visible(v.size()).contains(n.rect().max())
        })
    }));
}

#[guiraffe_gpui::test]
fn review2_portable_host_isolation(cx: &mut TestAppContext) {
    use guiraffe_gpui::{Context, InputEvent, Render, ScrollEvent, Styled};
    struct Sibling(Rc<Cell<usize>>);
    impl Render for Sibling {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            div()
        }
    }
    struct Host {
        flow: Entity<crate::Flow>,
        sibling: Entity<Sibling>,
        renders: Rc<Cell<usize>>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            let _ = self.flow.read(cx).graph().nodes.len();
            div()
                .size_full()
                .child(self.flow.clone())
                .child(self.sibling.clone())
        }
    }
    let a = Rc::new(Cell::new(0));
    let b = Rc::new(Cell::new(0));
    let (w, flow) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        let flow = cx.new(|cx| crate::Flow::new(fixture(), cx).expect("flow"));
        let (w, _) =
            guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
                let sibling = cx.new(|_| Sibling(b.clone()));
                cx.new(|_| Host {
                    flow: flow.clone(),
                    sibling,
                    renders: a.clone(),
                })
            })
            .expect("window");
        (w, flow)
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    })
    .expect("initial");
    let before = (a.get(), b.get());
    let camera = flow.read_with(cx, |flow, _| flow.viewport());
    for _ in 0..5 {
        w.update(cx, |_, w, cx| {
            w.dispatch_event(
                ScrollEvent {
                    position: point(px(300.), px(300.)),
                    delta: ScrollDelta::Pixels(point(px(10.), px(0.))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            w.draw(cx).clear(cx);
        })
        .expect("pan");
    }
    assert_eq!(
        flow.read_with(cx, |flow, _| flow.viewport().pan),
        camera.pan + WorldPoint::new(50., 0.)
    );
    assert_eq!(
        (a.get(), b.get()),
        before,
        "pan changed unrelated host/sibling"
    );
}

#[guiraffe_gpui::test]
fn handle_centers_match_world_endpoints_at_every_zoom(cx: &mut TestAppContext) {
    let (w, view) = open(cx);
    for zoom in [0.6, 1.0, 2.0] {
        view.update(cx, |view, cx| {
            view.set_viewport(
                Viewport {
                    pan: WorldPoint::new(20., 30.),
                    zoom,
                },
                cx,
            )
        })
        .expect("set viewport");
        w.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let node = window.find(("flow-node", 1u64)).bounds();
            let input = window
                .within(("flow-node", 1u64))
                .find("handle-in")
                .bounds();
            let output = window
                .within(("flow-node", 1u64))
                .find("handle-out")
                .bounds();
            assert!(
                (input.center().x - node.left()).abs() < px(0.01),
                "input must lie on node edge: {input:?} {node:?}"
            );
            assert!(
                (output.center().x - node.right()).abs() < px(0.01),
                "output must lie on node edge"
            );
            assert!(
                (input.center().y - node.center().y).abs() < px(0.01),
                "handle y must match edge route"
            );
        })
        .expect("frame");
    }
}

#[guiraffe_gpui::test]
fn minimap_drag_continuously_updates_camera_without_moving_nodes(cx: &mut TestAppContext) {
    let (w, view) = open(cx);
    let old_graph = view.read_with(cx, |v, _| v.graph().clone());
    let before = view.read_with(cx, |v, _| v.viewport());
    let (from, to, expected) = w
        .update(cx, |_, window, _| {
            let b = window.find("flow").bounds();
            let size = WorldPoint::new(b.size.width.as_f32(), b.size.height.as_f32());
            let from = crate::paint::minimap_rect(size).center();
            let to = from + WorldPoint::new(20., 10.);
            let bounds = old_graph.bounds().expect("graph bounds");
            let world = crate::paint::minimap_world(to, size, bounds);
            (
                b.origin + point(px(from.x), px(from.y)),
                b.origin + point(px(to.x), px(to.y)),
                size * 0.5 - world * before.zoom,
            )
        })
        .expect("map");
    w.update(cx, |_, w, cx| w.drag(from, to, cx)).expect("drag");
    let after = view.read_with(cx, |v, _| v.viewport());
    assert!(
        after.pan.distance(expected) < 0.01,
        "minimap only handled press: {:?}, expected {:?}",
        after.pan,
        expected
    );
    assert_eq!(view.read_with(cx, |v, _| v.graph().clone()), old_graph);
}
/// API conventions §12: toolbar buttons are named, not tab stops outside a focus scope, and the
/// canvas is exposed as a named Canvas.
#[guiraffe_gpui::test]
fn toolbar_and_canvas_accessibility(cx: &mut TestAppContext) {
    use guiraffe_gpui::test::TestQueryExt;
    let (window, _) = open(cx);
    window
        .update(cx, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("flow").role(),
                Some(guiraffe_gpui::Role::Canvas)
            );
            assert_eq!(window.find("flow").label(), Some("Flow diagram"));
            for label in ["Zoom in", "Zoom out", "Fit to view", "Undo", "Redo"] {
                assert_eq!(
                    window.find_by_label(label).role(),
                    Some(guiraffe_gpui::Role::Button),
                    "{label}"
                );
            }
            // No tab stops outside a focus scope: Tab never lands on a toolbar button.
            window.focus_next(cx);
            window.render_frame(cx);
            for id in [
                "flow-zoom-in",
                "flow-zoom-out",
                "flow-fit",
                "flow-undo",
                "flow-redo",
            ] {
                assert_ne!(window.find(id).focused(), Some(true), "{id} is a tab stop");
            }
        })
        .expect("update");
}

#[guiraffe_gpui::test]
fn background_layout_previews_then_commits_one_undoable_edit(cx: &mut TestAppContext) {
    use crate::core::{AutoLayout, LayoutOptions};
    use std::time::Duration;

    let state = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        cx.set_reduce_motion(false);
        cx.new(|cx| crate::FlowState::new(fixture(), cx).expect("state"))
    });
    let original = state.read_with(cx, |state, _| state.graph().nodes[&1].pos);
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.arrange(
                AutoLayout::Grid { columns: 1 },
                LayoutOptions::default(),
                Duration::from_millis(64),
                cx,
            );
        })
    });
    cx.run_until_parked();
    state.read_with(cx, |state, cx| {
        assert!(state.viewport_entity().read(cx).layout_preview.is_some());
        assert_eq!(state.graph().nodes[&1].pos, original);
    });
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            assert_eq!(state.graph().nodes[&1].pos, WorldPoint::default());
            assert!(state.viewport_entity().read(cx).layout_preview.is_none());
            state.undo(cx);
            assert_eq!(state.graph().nodes[&1].pos, original);
            assert!(!state.editor.can_undo());
        })
    });
}

#[guiraffe_gpui::test]
fn cancelling_background_layout_keeps_the_document(cx: &mut TestAppContext) {
    use crate::core::{AutoLayout, LayoutOptions};
    use std::time::Duration;

    let original = fixture();
    let state = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        cx.new(|cx| crate::FlowState::new(original.clone(), cx).expect("state"))
    });
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.arrange(
                AutoLayout::Grid { columns: 1 },
                LayoutOptions::default(),
                Duration::ZERO,
                cx,
            );
            state.cancel_layout(cx);
        })
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert_eq!(state.graph(), &original);
        assert!(!state.editor.can_undo());
    });
}

/// Port anchors are where the ports are painted, at any pan and zoom (#151).
#[guiraffe_gpui::test]
fn port_anchors_match_the_painted_ports_at_every_pan_and_zoom(cx: &mut TestAppContext) {
    let (w, view) = open(cx);
    for (pan, zoom) in [
        ((0., 0.), 1.0),
        ((20., 30.), 0.6),
        ((-140., 55.), 2.0),
        ((7.5, -3.25), 1.3),
    ] {
        view.update(cx, |view, cx| {
            view.set_viewport(
                Viewport {
                    pan: WorldPoint::new(pan.0, pan.1),
                    zoom,
                },
                cx,
            )
        })
        .expect("set viewport");
        w.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let node = window.find(("flow-node", 1u64)).bounds();
            let card = view.read(cx);
            let bounds = card.node_bounds(1).expect("node bounds");
            assert!(
                (bounds.origin.x - node.origin.x).abs() < px(0.5)
                    && (bounds.origin.y - node.origin.y).abs() < px(0.5)
                    && (bounds.size.width - node.size.width).abs() < px(0.5)
                    && (bounds.size.height - node.size.height).abs() < px(0.5),
                "node bounds {bounds:?} against painted {node:?} at {pan:?} x{zoom}"
            );
            for (port, handle, side) in [
                ("in", "handle-in", crate::core::Side::Left),
                ("out", "handle-out", crate::core::Side::Right),
            ] {
                let painted = window
                    .within(("flow-node", 1u64))
                    .find(handle)
                    .bounds()
                    .center();
                let anchor = card.port_anchor(1, port).expect("port anchor");
                assert!(
                    (anchor.position.x - painted.x).abs() < px(0.5)
                        && (anchor.position.y - painted.y).abs() < px(0.5),
                    "{port} anchor {anchor:?} against painted {painted:?} at {pan:?} x{zoom}"
                );
                assert_eq!(anchor.side, side);
                assert!(anchor.visible);
            }
            assert_eq!(card.port_anchor(1, "nope"), None);
            assert_eq!(card.node_bounds(99), None);
        })
        .expect("frame");
    }
    // Panned off the canvas: the position follows, flagged not visible.
    view.update(cx, |view, cx| {
        view.set_viewport(
            Viewport {
                pan: WorldPoint::new(-5_000., 0.),
                zoom: 1.0,
            },
            cx,
        )
    })
    .expect("set viewport");
    w.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let anchor = view.read(cx).port_anchor(1, "in").expect("anchor");
        assert!(!anchor.visible, "{anchor:?}");
        assert!(anchor.position.x < px(0.));
    })
    .expect("frame");
}

/// `AnchorsMoved` fires once per frame on a pan, a zoom, a node move and a layout change,
/// and not on a repaint that moves nothing (#151).
#[guiraffe_gpui::test]
fn anchors_moved_fires_on_pan_zoom_move_and_layout_only(cx: &mut TestAppContext) {
    let (w, view) = open(cx);
    let fired = Rc::new(Cell::new(0usize));
    let _subscription = cx.update(|cx| {
        let fired = fired.clone();
        cx.subscribe(&view, move |_, _: &crate::AnchorsMoved, _| {
            fired.set(fired.get() + 1)
        })
    });
    let frame = |cx: &mut TestAppContext| {
        w.update(cx, |_, window, cx| window.render_frame(cx))
            .expect("frame");
        cx.run_until_parked();
    };
    frame(cx);
    let base = fired.get();
    let expect = |cx: &mut TestAppContext, what: &str, more: usize| {
        frame(cx);
        assert_eq!(fired.get() - base, more, "after {what}");
    };

    view.update(cx, |_, cx| cx.notify());
    expect(cx, "an unrelated repaint", 0);

    let set = |view: &Entity<Flow>, pan: (f32, f32), zoom: f32, cx: &mut TestAppContext| {
        view.update(cx, |view, cx| {
            view.set_viewport(
                Viewport {
                    pan: WorldPoint::new(pan.0, pan.1),
                    zoom,
                },
                cx,
            )
        })
        .expect("set viewport");
    };
    set(&view, (40., 10.), 1.0, cx);
    expect(cx, "a pan", 1);
    set(&view, (40., 10.), 1.5, cx);
    expect(cx, "a zoom", 2);
    view.update(cx, |view, cx| {
        view.edit(
            |graph| {
                if let Some(node) = graph.nodes.get_mut(&1) {
                    node.pos = WorldPoint::new(100., 160.);
                }
                Ok(())
            },
            cx,
        )
        .expect("move")
    });
    expect(cx, "a node move", 3);
    view.update(cx, |view, cx| {
        view.edit(
            |graph| {
                if let Some(node) = graph.nodes.get_mut(&2) {
                    node.size = WorldPoint::new(220., 90.);
                }
                Ok(())
            },
            cx,
        )
        .expect("resize")
    });
    expect(cx, "a layout change", 4);
    view.update(cx, |_, cx| cx.notify());
    expect(cx, "another unrelated repaint", 4);

    // A drag: moving fires, and so does Shift locking it to its dominant axis with the
    // pointer still, since the painted node moves back onto the axis.
    let drag = |view: &Entity<Flow>, dominant: bool, cx: &mut TestAppContext| {
        view.update(cx, |view, cx| {
            let origin = WorldPoint::new(100., 160.);
            let origins: std::sync::Arc<std::collections::BTreeMap<_, _>> =
                std::sync::Arc::new([(1, origin)].into_iter().collect());
            let (roots, axes) = match &view.interaction.gesture {
                Some(crate::Gesture::Move { roots, axes, .. }) => (roots.clone(), axes.clone()),
                _ => (origins.clone(), Default::default()),
            };
            let origins = match &view.interaction.gesture {
                Some(crate::Gesture::Move { origins, .. }) => origins.clone(),
                _ => origins,
            };
            view.interaction.gesture = Some(crate::Gesture::Move {
                start: origin,
                origins,
                roots,
                axes,
                delta: WorldPoint::new(60., 20.),
                dominant,
            });
            cx.notify();
        });
    };
    drag(&view, false, cx);
    expect(cx, "a drag", 5);
    drag(&view, true, cx);
    expect(cx, "Shift locking the drag to its dominant axis", 6);
    drag(&view, true, cx);
    expect(cx, "the same locked drag", 6);
}

#[guiraffe_gpui::test]
fn a_host_preview_shifts_hides_and_adds_without_history_or_cancelling_a_drag(
    cx: &mut TestAppContext,
) {
    use crate::core::{Edge, GraphPatch};
    let (w, view) = open(cx);
    view.update(cx, |view, cx| {
        view.edit(
            |graph| {
                graph.edges.insert(1, Edge::new(1, 1, 2));
                Ok(())
            },
            cx,
        )
        .expect("edge");
    });
    let frame = |cx: &mut TestAppContext| {
        w.update(cx, |_, window, cx| window.render_frame(cx))
            .expect("frame");
        cx.run_until_parked();
    };
    frame(cx);
    let read = |cx: &mut TestAppContext| {
        view.read_with(cx, |view, _| {
            (
                view.node_bounds(2).expect("bounds").origin,
                view.visible_counts().1,
                view.interaction.editor.undo_depth(),
                view.graph().clone(),
            )
        })
    };
    let (origin, edges, depth, graph) = read(cx);
    assert_eq!(edges, 1);

    // A drag of node 1 is in progress.
    view.update(cx, |view, _| {
        view.interaction.gesture = Some(crate::Gesture::Move {
            start: WorldPoint::new(90., 130.),
            origins: std::sync::Arc::new([(1, WorldPoint::new(80., 120.))].into_iter().collect()),
            roots: std::sync::Arc::new([(1, WorldPoint::new(80., 120.))].into_iter().collect()),
            axes: Default::default(),
            delta: WorldPoint::new(0., 40.),
            dominant: false,
        });
    });
    let patch = GraphPatch::default()
        .offset(2, WorldPoint::new(0., 100.))
        .hide_edge(1);
    view.update(cx, |view, cx| view.set_preview(Some(patch.clone()), cx))
        .expect("preview");
    frame(cx);
    let (shifted, hidden, after_depth, after_graph) = read(cx);
    assert_eq!(
        shifted.y - origin.y,
        px(100.),
        "node 2 drawn 100 lower at zoom 1"
    );
    assert_eq!(shifted.x, origin.x);
    assert_eq!(hidden, 0, "the hidden edge is not drawn");
    assert_eq!(after_depth, depth, "no history entry");
    assert_eq!(after_graph, graph, "the document is untouched");
    assert!(
        view.read_with(cx, |view, _| view.interaction.gesture.is_some()),
        "the drag carries on"
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.preview().cloned()),
        Some(patch)
    );

    // An added edge is drawn; a bad patch is refused and leaves the preview.
    let added = GraphPatch::default().add_edge(Edge::new(9, 2, 1));
    view.update(cx, |view, cx| view.set_preview(Some(added.clone()), cx))
        .expect("added");
    frame(cx);
    assert_eq!(read(cx).1, 2);
    let bad = GraphPatch::default().add_edge(Edge::new(1, 1, 2));
    assert!(
        view.update(cx, |view, cx| view.set_preview(Some(bad), cx))
            .is_err()
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.preview().cloned()),
        Some(added)
    );

    // Cleared: the document again.
    view.update(cx, |view, cx| view.set_preview(None, cx))
        .expect("clear");
    frame(cx);
    let (back, edges, ..) = read(cx);
    assert_eq!((back, edges), (origin, 1));
}

pub(crate) fn gutter_route(
    graph: &Graph,
    edge: &crate::core::Edge,
    y: f32,
) -> crate::core::EdgePolyline {
    let path = crate::core::EdgePath::new(graph, edge, None, None).expect("default path");
    let from = *path.points.first().expect("source");
    let to = *path.points.last().expect("target");
    crate::core::EdgePolyline::new(vec![
        from,
        WorldPoint::new(from.x, y),
        WorldPoint::new(to.x, y),
        to,
    ])
    .expect("host route")
}

#[guiraffe_gpui::test]
fn committed_gutter_is_painted_and_picked_and_can_be_reset(cx: &mut TestAppContext) {
    use crate::core::{Edge, Marker, StrokeStyle};

    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        let mut edge = Edge::new(1, 1, 2);
        edge.stroke = Some(StrokeStyle::DASHED);
        edge.marker_end = Marker::ArrowClosed;
        let path = gutter_route(v.graph(), &edge, 280.);
        v.edit(
            |g| {
                g.edges.insert(1, edge);
                Ok(())
            },
            cx,
        )
        .expect("edge");
        let depth = v.interaction.editor.undo_depth();
        assert!(
            v.update_edge_routes(
                v.edge_route_revision(),
                crate::EdgeRouteUpdate::Committed {
                    changes: &[(1, Some(path))],
                    clear_preview: false
                },
                cx,
            )
            .expect("set")
        );
        assert_eq!(v.interaction.editor.undo_depth(), depth);
    });
    let side = point(px(360.), px(280.));
    let sample = w
        .update(cx, |_, w, cx| {
            w.render_frame(cx);
            let flow = v.read(cx);
            let bounds = w.find("flow").bounds();
            let hit = flow.edge_at(bounds.origin + side).expect("gutter hit");
            assert_eq!(hit.edge, 1);
            assert_eq!(hit.point, WorldPoint::new(360., 280.));
            let sample = flow
                .edge_centerline_at(bounds.origin + side)
                .expect("gutter centerline");
            assert_eq!(sample.hit, hit);
            assert!(!sample.preview_only);
            assert_eq!(sample.segment, 1);
            assert_eq!(sample.points()[sample.segment].y, 280.);
            assert_eq!(sample.points()[sample.segment + 1].y, 280.);
            let a = sample.points()[sample.segment];
            let b = sample.points()[sample.segment + 1];
            assert!((a.x + (b.x - a.x) * sample.fraction - hit.point.x).abs() < 0.001);
            assert_eq!(sample.bounds, bounds);
            assert_eq!(sample.viewport, flow.viewport());
            assert_eq!(sample.revision, flow.edge_route_revision());
            assert_eq!(flow.meshes.borrow().marker_batches, 1);
            w.click_at("flow", side, cx);
            w.render_frame(cx);
            assert!(v.read(cx).edge_centerline_is_current(&sample));
            sample
        })
        .expect("frame");
    assert!(v.read_with(cx, |v, _| v.selected_edges().contains(&1)));
    v.update(cx, |v, cx| {
        assert!(
            v.update_edge_routes(
                v.edge_route_revision(),
                crate::EdgeRouteUpdate::Committed {
                    changes: &[(1, None)],
                    clear_preview: false
                },
                cx,
            )
            .expect("reset")
        );
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let bounds = w.find("flow").bounds();
        assert!(v.read(cx).edge_at(bounds.origin + side).is_none());
        assert!(!v.read(cx).edge_centerline_is_current(&sample));
        let at = bounds.origin + point(px(360.), px(156.));
        let fallback = v.read(cx).edge_centerline_at(at).expect("fallback");
        assert_eq!(fallback.hit, v.read(cx).edge_at(at).expect("fallback hit"));
        assert_eq!(fallback.hit.edge, 1);
        assert!(fallback.points().iter().all(|p| (p.y - 156.).abs() < 0.001));
    })
    .expect("reset frame");
}

#[guiraffe_gpui::test]
fn routed_preview_replaces_pick_geometry_and_clears_on_cancel(cx: &mut TestAppContext) {
    use crate::{EdgeRouteUpdate, core::Edge};

    let (w, v) = open(cx);
    let stale = v.update(cx, |v, cx| {
        let edge = Edge {
            stroke_width: crate::core::EdgeStrokeWidth::new(20.),
            ..Edge::new(1, 1, 2)
        };
        let committed = gutter_route(v.graph(), &edge, 280.);
        let preview = gutter_route(v.graph(), &edge, 340.);
        v.edit(
            |g| {
                g.edges.insert(1, edge);
                Ok(())
            },
            cx,
        )
        .expect("edge");
        let revision = v.edge_route_revision();
        v.update_edge_routes(
            revision,
            EdgeRouteUpdate::Committed {
                changes: &[(1, Some(committed))],
                clear_preview: false,
            },
            cx,
        )
        .expect("committed");
        v.update_edge_routes(
            revision,
            EdgeRouteUpdate::Preview(&[(1, Some(preview.clone()))]),
            cx,
        )
        .expect("preview");
        assert!(
            v.update_edge_routes(
                revision,
                EdgeRouteUpdate::Committed {
                    changes: &[(999, Some(preview))],
                    clear_preview: true,
                },
                cx,
            )
            .is_err()
        );
        assert_eq!(v.edge_route_revision(), revision);
        revision
    });
    // Both host routes should be pickable beyond the usual 6 px tolerance.
    let edge1 = point(px(360.), px(288.));
    let moved = point(px(360.), px(348.));
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let bounds = w.find("flow").bounds();
        assert!(v.read(cx).edge_at(bounds.origin + edge1).is_none());
        assert_eq!(
            v.read(cx).edge_at(bounds.origin + moved).map(|h| h.edge),
            Some(1)
        );
        {
            let flow = v.read(cx);
            let mut painted = flow.painted_routes.borrow_mut();
            let frame = painted.as_mut().expect("painted routes");
            let actual_clip = frame.clip;
            frame.clip.origin.y = bounds.origin.y + px(345.);
            frame.clip.size.height = actual_clip.bottom() - frame.clip.origin.y;
            let cursor = bounds.origin + moved;
            let mut scratch = crate::routes::RouteScratch::default();
            let detailed = frame
                .centerline(cursor, &mut scratch)
                .expect("visible stroke");
            assert_eq!(Some(detailed.hit), frame.hit(cursor, &mut scratch));
            assert_eq!(detailed.clip, frame.clip);
            assert_eq!(detailed.hit.point, WorldPoint::new(360., 340.));
            let from = detailed.points()[detailed.segment];
            let to = detailed.points()[detailed.segment + 1];
            assert!((from + (to - from) * detailed.fraction).distance(detailed.hit.point) < 0.001);
            frame.clip = actual_clip;
        }
        w.click_at("flow", moved, cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(v.read(cx).edge_at(bounds.origin + moved).is_none());
        assert_eq!(
            v.read(cx).edge_at(bounds.origin + edge1).map(|h| h.edge),
            Some(1)
        );
    })
    .expect("cancel frame");
    v.update(cx, |v, cx| {
        assert!(
            v.update_edge_routes(stale, EdgeRouteUpdate::Preview(&[(1, None)]), cx)
                .is_err()
        );
    });
}

#[guiraffe_gpui::test]
fn patch_added_route_is_pickable_and_hidden_route_stays_hidden_under_camera(
    cx: &mut TestAppContext,
) {
    use crate::{
        EdgeRouteUpdate,
        core::{Edge, EdgePolyline, GraphPatch},
    };

    let (w, v) = open(cx);
    v.update(cx, |v, cx| {
        let original = Edge::new(1, 1, 2);
        let committed = gutter_route(v.graph(), &original, 280.);
        v.edit(
            |g| {
                g.edges.insert(1, original);
                Ok(())
            },
            cx,
        )
        .expect("edge");
        v.update_edge_routes(
            v.edge_route_revision(),
            EdgeRouteUpdate::Committed {
                changes: &[(1, Some(committed))],
                clear_preview: false,
            },
            cx,
        )
        .expect("committed");

        let added = Edge::new(2, 1, 2);
        v.set_preview(
            Some(
                GraphPatch::default()
                    .hide_edge(1)
                    .offset(1, WorldPoint::new(0., 40.))
                    .add_edge(added.clone()),
            ),
            cx,
        )
        .expect("patch");
        let from = v.edge_route_anchor(&added.source).expect("shown source");
        let to = v.edge_route_anchor(&added.target).expect("shown target");
        assert_eq!(from.y, 196.);
        let preview = EdgePolyline::new(vec![
            from,
            WorldPoint::new(from.x, 340.),
            WorldPoint::new(to.x, 340.),
            to,
        ])
        .expect("route");
        let revision = v.edge_route_revision();
        v.update_edge_routes(
            revision,
            EdgeRouteUpdate::Preview(&[(2, Some(preview))]),
            cx,
        )
        .expect("preview");
        v.set_viewport(
            Viewport {
                zoom: 1.25,
                pan: WorldPoint::new(20., 10.),
            },
            cx,
        )
        .expect("camera");
        assert_eq!(v.edge_route_revision(), revision);
    });
    w.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let bounds = w.find("flow").bounds();
        let hidden = point(px(470.), px(360.));
        let shown = point(px(470.), px(435.));
        assert!(v.read(cx).edge_at(bounds.origin + hidden).is_none());
        assert!(
            v.read(cx)
                .edge_centerline_at(bounds.origin + hidden)
                .is_none()
        );
        let hit = v
            .read(cx)
            .edge_at(bounds.origin + shown)
            .expect("added route");
        assert_eq!(hit.edge, 2);
        assert!((hit.point.x - 360.).abs() < 0.001);
        assert!((hit.point.y - 340.).abs() < 0.001);
        let sample = v
            .read(cx)
            .edge_centerline_at(bounds.origin + shown)
            .expect("preview centerline");
        assert!(sample.preview_only);
        assert_eq!(sample.hit, hit);
        assert_eq!(sample.viewport.zoom, 1.25);
        assert_eq!(sample.viewport.pan, WorldPoint::new(20., 10.));
        assert!(sample.clip.contains(&(bounds.origin + shown)));
        assert!(v.read(cx).edge_centerline_is_current(&sample));
        assert!(
            v.read(cx)
                .edge_at(bounds.origin - point(px(1.), px(1.)))
                .is_none()
        );
        {
            // Exercise a parent content mask inset from the canvas's origin.
            let flow = v.read(cx);
            let mut painted = flow.painted_routes.borrow_mut();
            let frame = painted.as_mut().expect("painted routes");
            let clip = frame.clip;
            frame.clip.size.width = px(469.);
            assert!(!frame.centerline_is_current(&sample));
            let mut scratch = crate::routes::RouteScratch::default();
            assert!(
                frame
                    .centerline(bounds.origin + shown, &mut scratch)
                    .is_none()
            );
            frame.clip = clip;
        }
        w.click_at("flow", shown, cx);
        assert!(v.read(cx).selected_edges().is_empty());
        v.update(cx, |v, cx| v.set_preview(None, cx).expect("end patch"));
        w.render_frame(cx);
        assert!(!v.read(cx).edge_centerline_is_current(&sample));
        assert!(v.read(cx).edge_at(bounds.origin + shown).is_none());
        assert_eq!(
            v.read(cx).edge_at(bounds.origin + hidden).map(|h| h.edge),
            Some(1)
        );
    })
    .expect("preview and camera");
}

/// Fading nodes (#285) is view state: it re-renders only the cards whose fade changed, and
/// touches no document, scene, layout or history.
#[guiraffe_gpui::test]
fn node_emphasis_renders_only_the_changed_cards(cx: &mut TestAppContext) {
    use guiraffe_flow_core::NodeEmphasis;
    let (window, view) = open(cx);
    let frame = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
            .expect("frame");
    };
    window
        .update(cx, |_, window, cx| window.render_frame(cx))
        .expect("first frame");
    frame(cx);
    let card_renders = |cx: &mut TestAppContext| {
        view.read_with(cx, |v, cx| {
            [1u64, 2].map(|id| v.nodes.get(&id).map_or(0, |c| c.read(cx).renders))
        })
    };
    let before = card_renders(cx);
    assert!(before.iter().all(|r| *r > 0), "both cards are entities");
    let (scene, revisions) = view.read_with(cx, |v, _| {
        let scene = v.interaction.editor.scene_shared();
        let revisions = [1u64, 2].map(|id| scene.node_revision(id));
        (scene, revisions)
    });

    // Focus node 1: node 2 fades.
    let changed = view.update(cx, |v, cx| {
        v.set_node_emphasis(NodeEmphasis::Focus([1].into()), cx)
    });
    assert!(changed);
    frame(cx);
    let after = card_renders(cx);
    assert_eq!(after[0], before[0], "the bright card is reused");
    assert_eq!(after[1], before[1] + 1, "the faded card renders once");
    view.read_with(cx, |v, cx| {
        assert!(v.nodes[&2].read(cx).dimmed.is_some());
        assert!(v.nodes[&1].read(cx).dimmed.is_none());
        let now = v.interaction.editor.scene_shared();
        assert!(std::sync::Arc::ptr_eq(&scene, &now), "no new scene");
        assert_eq!([1u64, 2].map(|id| now.node_revision(id)), revisions);
        assert!(!v.interaction.editor.can_undo(), "no history");
    });

    // The same emphasis again is a no-op; an equivalent one renders no card.
    assert!(!view.update(cx, |v, cx| {
        v.set_node_emphasis(NodeEmphasis::Focus([1].into()), cx)
    }));
    view.update(cx, |v, cx| {
        v.set_node_emphasis(NodeEmphasis::Dim([2].into()), cx)
    });
    frame(cx);
    assert_eq!(card_renders(cx), after);

    // Clearing it brings node 2 back with one more render.
    view.update(cx, |v, cx| v.set_node_emphasis(NodeEmphasis::None, cx));
    frame(cx);
    assert_eq!(card_renders(cx), [after[0], after[1] + 1]);
}

/// Live tooltips (#285): a port's and an edge's tooltip come from the host's readouts and
/// follow their live value with zero canvas and zero card renders.
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn live_tooltips_follow_their_value_without_rendering_the_canvas(cx: &mut TestAppContext) {
    use crate::TipTarget;
    use guiraffe_components::{AnyReadout, LiveReadout};
    use guiraffe_core::live::{LiveCell, LivePublisher};
    use guiraffe_gpui::{Modifiers, VisualTestContext};
    use std::time::Duration;
    cx.update(guiraffe_components::kit::init);
    let mut graph = fixture();
    graph.edges.insert(1, crate::core::Edge::new(1, 1, 2));
    let (view, vcx) = cx.add_window_view(|_, cx| {
        Flow::new(graph, cx)
            .expect("flow")
            .options(crate::FlowOptions {
                fit_on_init: false,
                minimap: false,
                controls: false,
                toolbar: false,
                ..Default::default()
            })
    });
    let (cutoff, port_tip, edge_tip, asked) = vcx.update(|_, cx| {
        let cutoff = LiveCell::new(1200f32, cx);
        let port_tip = LiveReadout::cell(&cutoff, |hz: f32| format!("Cutoff · {hz} Hz").into(), cx);
        let edge_tip = LiveReadout::cell(&cutoff, |hz: f32| format!("Signal · {hz} Hz").into(), cx);
        (
            cutoff,
            port_tip,
            edge_tip,
            Rc::new(std::cell::RefCell::new(Vec::<TipTarget>::new())),
        )
    });
    vcx.update(|_, cx| {
        let (port_tip, edge_tip, asked) = (port_tip.clone(), edge_tip.clone(), asked.clone());
        view.update(cx, |flow, cx| {
            flow.set_live_tooltips(
                Some(move |target: &TipTarget, _: &mut App| {
                    asked.borrow_mut().push(target.clone());
                    match target {
                        TipTarget::Port(port) if port.node == 2 && port.handle == "in" => {
                            Some(AnyReadout::from(&port_tip))
                        }
                        TipTarget::Edge(1) => Some(AnyReadout::from(&edge_tip)),
                        _ => None,
                    }
                }),
                cx,
            )
        });
    });
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    let publish = |vcx: &mut VisualTestContext, hz: f32| {
        vcx.update(|_, cx| {
            cutoff.set(hz);
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
    };
    let renders = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let flow = view.read(cx);
            let cards: usize = flow.nodes.values().map(|c| c.read(cx).renders).sum();
            (flow.renders, cards)
        })
    };
    let hover = |vcx: &mut VisualTestContext, at: guiraffe_gpui::Point<guiraffe_gpui::Pixels>| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        vcx.executor().advance_clock(Duration::from_millis(800));
        vcx.run_until_parked();
    };

    // The port: hover its marker.
    let port = vcx.update(|_, cx| view.read(cx).port_anchor(2, "in").expect("anchor").position);
    hover(vcx, port);
    assert!(
        vcx.debug_bounds("live-readout").is_some(),
        "port tooltip shown"
    );
    assert_eq!(vcx.update(|_, cx| port_tip.text(cx)), "Cutoff · 1200 Hz");
    let before = renders(vcx);
    publish(vcx, 1250.);
    assert_eq!(vcx.update(|_, cx| port_tip.text(cx)), "Cutoff · 1250 Hz");
    assert!(vcx.debug_bounds("live-readout").is_some());
    assert_eq!(
        renders(vcx),
        before,
        "a live update renders no canvas or card"
    );

    // The edge: hover the middle of its straight run (both nodes share a row).
    let (a, b) = vcx.update(|_, cx| {
        let flow = view.read(cx);
        (
            flow.port_anchor(1, "out").expect("out").position,
            flow.port_anchor(2, "in").expect("in").position,
        )
    });
    let middle = point((a.x + b.x) / 2., (a.y + b.y) / 2.);
    hover(vcx, point(middle.x, middle.y - px(40.)));
    hover(vcx, middle);
    // The zone appears under the pointer; the tooltip opens as the pointer moves on.
    hover(vcx, point(middle.x + px(1.), middle.y));
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).tip_edge.as_ref().map(|tip| tip.edge)),
        Some(1),
        "the edge under the pointer"
    );
    assert!(
        vcx.debug_bounds("live-readout").is_some(),
        "edge tooltip shown"
    );
    let before = renders(vcx);
    publish(vcx, 1300.);
    assert_eq!(vcx.update(|_, cx| edge_tip.text(cx)), "Signal · 1300 Hz");
    assert_eq!(
        renders(vcx),
        before,
        "a live update renders no canvas or card"
    );
    let edge_asks = |asked: &std::cell::RefCell<Vec<TipTarget>>| {
        asked
            .borrow()
            .iter()
            .filter(|t| **t == TipTarget::Edge(1))
            .count()
    };
    assert_eq!(
        edge_asks(&asked),
        1,
        "asked once when the pointer reached the edge"
    );
    // Moving along the edge, past the zone, moves the zone but does not ask again.
    hover(vcx, point(middle.x + px(20.), middle.y));
    hover(vcx, point(middle.x + px(21.), middle.y));
    assert_eq!(edge_asks(&asked), 1, "not asked again for the same edge");

    // The zone takes no clicks: the edge under it is still selected by one.
    vcx.simulate_click(point(middle.x + px(1.), middle.y), Modifiers::default());
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| view.read(cx).selected_edges().contains(&1)));

    // Leaving the edge drops the zone.
    hover(vcx, point(middle.x, middle.y - px(40.)));
    assert!(vcx.update(|_, cx| view.read(cx).tip_edge.is_none()));

    // Back on the edge, then the edge is deleted with the pointer still: the zone and its
    // tooltip go, and the host is never asked about the dead edge.
    hover(vcx, middle);
    hover(vcx, point(middle.x + px(1.), middle.y));
    assert!(
        vcx.debug_bounds("live-readout").is_some(),
        "edge tooltip shown again"
    );
    let asks = asked.borrow().len();
    view.update(vcx, |flow, cx| {
        flow.edit(
            |g| {
                g.edges.remove(&1);
                Ok(())
            },
            cx,
        )
    })
    .expect("delete");
    vcx.run_until_parked();
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    assert!(
        vcx.update(|_, cx| view.read(cx).tip_edge.is_none()),
        "zone dropped"
    );
    assert!(vcx.debug_bounds("live-readout").is_none(), "no tooltip");
    assert_eq!(
        asked.borrow().len(),
        asks,
        "the provider is not asked about a dead edge"
    );
}

/// Ghost nodes (#297): a node absent from the graph draws the same card and ports as the
/// committed node, at the canvas's zoom and its own graph position.
#[guiraffe_gpui::test]
fn ghost_node_matches_committed_card_geometry_at_zoom(cx: &mut TestAppContext) {
    let (w, view) = open(cx);
    let zoom = 1.7;
    let offset = WorldPoint::new(0., 160.);
    view.update(cx, |view, cx| {
        view.set_viewport(
            Viewport {
                pan: WorldPoint::new(-40., -60.),
                zoom,
            },
            cx,
        )
        .expect("viewport");
        let mut ghost = view.graph().nodes[&1].clone();
        ghost.pos = ghost.pos + offset;
        // Not in the graph: the id is the ghost's own business.
        ghost.id = 77;
        assert!(view.set_ghost_nodes([ghost.clone()], cx));
        assert!(!view.set_ghost_nodes([ghost], cx), "unchanged");
    });
    w.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let shift = point(px(offset.x * zoom), px(offset.y * zoom));
        let node = window.find(("flow-node", 1u64)).bounds();
        let ghost = window.find(("flow-ghost", 77u64)).bounds();
        let close = |a: guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>,
                     b: guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>| {
            (a.origin.x - b.origin.x).abs() < px(0.01)
                && (a.origin.y - b.origin.y).abs() < px(0.01)
                && (a.size.width - b.size.width).abs() < px(0.01)
                && (a.size.height - b.size.height).abs() < px(0.01)
        };
        let moved = |b: guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>| {
            guiraffe_gpui::Bounds::new(b.origin + shift, b.size)
        };
        assert!(close(moved(node), ghost), "{node:?} {ghost:?}");
        for handle in ["handle-in", "handle-out"] {
            let committed = window.within(("flow-node", 1u64)).find(handle).bounds();
            let ghosted = window.within(("flow-ghost", 77u64)).find(handle).bounds();
            assert!(
                close(moved(committed), ghosted),
                "{handle}: {committed:?} {ghosted:?}"
            );
        }
    })
    .expect("frame");
    // Cleared: nothing drawn.
    view.update(cx, |view, cx| view.set_ghost_nodes([], cx));
    w.update(cx, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("flow-ghost", 77u64)).is_none());
    })
    .expect("frame");
}

/// A ghost over a node takes no input: clicks select the node beneath, port tooltips beneath
/// still open, and the graph, selection and history are untouched by the ghost itself.
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn ghost_node_is_inert_and_leaves_document_untouched(cx: &mut TestAppContext) {
    use crate::TipTarget;
    use guiraffe_components::{AnyReadout, LiveReadout};
    use guiraffe_core::live::LiveCell;
    use guiraffe_gpui::Modifiers;
    use std::time::Duration;
    cx.update(guiraffe_components::kit::init);
    let (view, vcx) = cx.add_window_view(|_, cx| {
        Flow::new(fixture(), cx)
            .expect("flow")
            .options(crate::FlowOptions {
                fit_on_init: false,
                minimap: false,
                controls: false,
                toolbar: false,
                ghost_node_opacity: 0.5,
                ..Default::default()
            })
    });
    let tip = vcx.update(|_, cx| {
        let cell = LiveCell::new(1f32, cx);
        LiveReadout::cell(&cell, |v: f32| format!("{v}").into(), cx)
    });
    let graph = vcx.update(|_, cx| {
        let tip = tip.clone();
        view.update(cx, |flow, cx| {
            flow.set_live_tooltips(
                Some(move |target: &TipTarget, _: &mut App| match target {
                    TipTarget::Port(port) if port.node == 2 => Some(AnyReadout::from(&tip)),
                    _ => None,
                }),
                cx,
            );
            // A ghost of node 2 exactly over node 2, same id.
            let ghost = flow.graph().nodes[&2].clone();
            flow.set_ghost_nodes([ghost], cx);
            flow.graph().clone()
        })
    });
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    // Hover the port beneath the ghost's port: its tooltip opens.
    let port = vcx.update(|_, cx| view.read(cx).port_anchor(2, "in").expect("anchor").position);
    vcx.simulate_mouse_move(port, None, Modifiers::default());
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("live-readout").is_some(),
        "port beneath the ghost takes hover"
    );
    vcx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let flow = view.read(cx);
        assert_eq!(flow.graph(), &graph);
        assert!(flow.selected_nodes().is_empty());
        assert!(!flow.interaction.editor.can_undo());
    });
    // Click the card body beneath the ghost: the node beneath is selected.
    let centre = vcx.update(|_, cx| view.read(cx).node_bounds(2).expect("bounds").center());
    vcx.simulate_click(centre, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let flow = view.read(cx);
        assert_eq!(
            flow.selected_nodes().iter().copied().collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(
            flow.graph().nodes.len(),
            2,
            "the ghost never joins the graph"
        );
        assert!(
            !flow.interaction.editor.can_undo(),
            "no history from the ghost"
        );
        assert_eq!(flow.ghost_nodes().len(), 1);
    });
}
