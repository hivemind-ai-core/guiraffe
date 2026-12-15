//! guiraffe-flow: a react-flow style node graph editor.

use std::cell::RefCell;

use guiraffe_components::Text;
use guiraffe_core::ColorName;
use guiraffe_flow::{
    Background, FlowCanvas, FlowEvent, FlowOptions, FlowState,
    core::{
        AutoLayout, ConnectionPolicy, Edge, EdgeType, Graph, LayoutCancellation, LayoutDirection,
        LayoutEngine, LayoutOptions, LayoutRouting, Node, Point,
    },
};
use guiraffe_gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement,
    SharedString, Styled, Window, div, px,
};

use super::column;
use crate::catalog::Entry;
use crate::events::EventLog;
use crate::knobs::{Applied, Knob, KnobValues, Preview, playground_with};

pub fn entries() -> Vec<Entry> {
    vec![
        Entry {
            krate: "flow",
            name: "Node graph",
            summary: "Drag nodes, connect handles, box-select, zoom and pan; undo/redo, minimap and controls. FlowState owns the document; FlowCanvas renders its viewport.",
            covers: &["FlowCanvas", "FlowState", "FlowViewport", "FlowGesture"],
            demo: flow,
        },
        Entry {
            krate: "flow",
            name: "Flow auto-layout",
            summary: "Arrange a graph with layered, tree, radial, grid or force-directed layout.",
            covers: &["FlowState", "FlowCanvas"],
            demo: auto_layout,
        },
    ]
}

fn graph() -> Result<Graph, guiraffe_flow::core::FlowError> {
    let edge = |id, s, t, label: &str, animated, edge_type| Edge {
        label: label.into(),
        animated,
        edge_type,
        ..Edge::new(id, s, t)
    };
    Graph::from_parts(
        [
            Node::new(1, "Webhook", Point::new(0., 140.)),
            Node::new(2, "Parse JSON", Point::new(240., 60.)),
            Node::new(3, "Validate", Point::new(240., 240.)),
            Node::new(4, "Enrich (LLM)", Point::new(500., 60.)),
            Node::new(5, "Dead letter", Point::new(500., 300.)),
            Node::new(6, "Postgres", Point::new(760., 120.)),
            Node::new(7, "Notify Slack", Point::new(760., 260.)),
        ],
        [
            edge(1, 1, 2, "payload", true, EdgeType::Bezier),
            edge(2, 1, 3, "", false, EdgeType::Bezier),
            edge(3, 2, 4, "", false, EdgeType::SmoothStep),
            edge(4, 3, 5, "invalid", false, EdgeType::Step),
            edge(5, 4, 6, "rows", true, EdgeType::Bezier),
            edge(6, 4, 7, "", false, EdgeType::Bezier),
            edge(7, 5, 7, "alert", false, EdgeType::Straight),
        ],
    )
}

/// The canvas is rebuilt when a knob changes: options are fixed at construction.
struct FlowDemo {
    state: RefCell<Option<Entity<FlowState>>>,
    error: Option<SharedString>,
    log: Entity<EventLog>,
    applied: Applied,
}

fn flow(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Live node graph (drag nodes, connect handles, box-select)",
        &[
            Knob::new("Background", &["dots", "lines", "cross", "none"]),
            Knob::toggle("Minimap").default(1),
            Knob::toggle("Controls").default(1),
            Knob::toggle("Toolbar").default(1),
            Knob::new("Snap grid", &["off", "20", "40"]).default(1),
            Knob::toggle("Allow cycles").default(1),
        ],
        |_, cx| FlowDemo {
            state: RefCell::new(None),
            error: None,
            log: EventLog::new(cx),
            applied: Applied::default(),
        },
        flow_preview,
        window,
        cx,
    )
}

fn flow_preview(
    d: &FlowDemo,
    v: &KnobValues,
    _: &mut Window,
    cx: &mut Context<Preview<FlowDemo>>,
) -> AnyElement {
    if d.applied.changed(v) {
        let options = FlowOptions {
            background: v
                .pick(
                    0,
                    &[
                        Background::Dots,
                        Background::Lines,
                        Background::Cross,
                        Background::None,
                    ],
                )
                .unwrap_or_default(),
            minimap: v.on(1),
            controls: v.on(2),
            toolbar: v.on(3),
            snap_grid: v.pick(4, &[None, Some(20.), Some(40.)]).flatten(),
            ..FlowOptions::default()
        };
        let policy = ConnectionPolicy {
            allow_cycles: v.on(5),
            ..ConnectionPolicy::default()
        };
        if let Ok(editor) = graph().and_then(guiraffe_flow::core::Editor::new) {
            let state = cx.new(|cx| {
                FlowState::from_editor(editor, cx)
                    .options(options)
                    .connection_policy(policy)
            });
            EventLog::watch_with(
                &d.log,
                &state,
                |e: &FlowEvent| match e {
                    FlowEvent::ViewportChanged(_) => "ViewportChanged".into(),
                    other => format!("{other:?}").into(),
                },
                cx,
            );
            *d.state.borrow_mut() = Some(state);
        }
    }
    let state = d.state.borrow().clone();
    let body = div().h(px(400.)).overflow_hidden();
    let body = match (state, &d.error) {
        (Some(s), _) => body.child(FlowCanvas::new(&s)),
        (None, Some(e)) => body.child(Text::new(e.clone()).color(ColorName::Red)),
        (None, None) => body.child(Text::new("Graph failed to build").color(ColorName::Red)),
    };
    column([body.into_any_element(), d.log.clone().into_any_element()])
}

struct LayoutDemo {
    state: Option<Entity<FlowState>>,
    applied: Applied,
}

fn auto_layout(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Preview",
        &[
            Knob::new("Engine", &["Layered", "Tree", "Radial", "Grid", "Force"]),
            Knob::new(
                "Direction",
                &[
                    "Left → right",
                    "Top → bottom",
                    "Right → left",
                    "Bottom → top",
                ],
            ),
            Knob::new("Spacing", &["Compact", "Comfortable", "Spacious"]).default(1),
            Knob::new("Routing", &["Orthogonal", "Spline"]),
            Knob::toggle("Pin Webhook"),
            Knob::toggle("Animate").default(1),
        ],
        |_, cx| LayoutDemo {
            state: initial_layout(cx),
            applied: Applied::default(),
        },
        |demo, values, _, cx| {
            let Some(state) = &demo.state else {
                return Text::new("Graph failed to build")
                    .color(ColorName::Red)
                    .into_any_element();
            };
            if demo.applied.changed(values) {
                let engine = values
                    .pick(
                        0,
                        &[
                            AutoLayout::Layered,
                            AutoLayout::Tree,
                            AutoLayout::Radial,
                            AutoLayout::Grid { columns: 3 },
                            AutoLayout::Force {
                                seed: 7,
                                iterations: 50,
                            },
                        ],
                    )
                    .unwrap_or_default();
                let options = LayoutOptions {
                    direction: values
                        .pick(
                            1,
                            &[
                                LayoutDirection::LeftToRight,
                                LayoutDirection::TopToBottom,
                                LayoutDirection::RightToLeft,
                                LayoutDirection::BottomToTop,
                            ],
                        )
                        .unwrap_or_default(),
                    spacing: values
                        .pick(
                            2,
                            &[
                                Point::new(40., 24.),
                                Point::new(80., 40.),
                                Point::new(128., 80.),
                            ],
                        )
                        .unwrap_or_else(|| LayoutOptions::default().spacing),
                    routing: values
                        .pick(3, &[LayoutRouting::Orthogonal, LayoutRouting::Spline])
                        .unwrap_or_default(),
                    pinned: if values.on(4) {
                        [1].into()
                    } else {
                        Default::default()
                    },
                    ..LayoutOptions::default()
                };
                let duration = std::time::Duration::from_millis(if values.on(5) { 240 } else { 0 });
                state.update(cx, |state, cx| state.arrange(engine, options, duration, cx));
            }
            div()
                .h(px(300.))
                .overflow_hidden()
                .child(FlowCanvas::new(state))
                .into_any_element()
        },
        window,
        cx,
    )
}

fn initial_layout(cx: &mut App) -> Option<Entity<FlowState>> {
    let mut graph = graph().ok()?;
    let ids: Vec<_> = graph.edges.keys().copied().collect();
    for id in ids {
        if let Some(edge) = graph.edges.get_mut(&id) {
            edge.label.clear();
            edge.animated = false;
        }
    }
    let result = AutoLayout::Layered
        .layout(
            &graph,
            &LayoutOptions::default(),
            &LayoutCancellation::default(),
        )
        .ok()?;
    let mut editor = guiraffe_flow::core::Editor::new(graph).ok()?;
    editor.apply_layout(&result).ok()?;
    Some(cx.new(|cx| {
        FlowState::from_editor(editor, cx).options(FlowOptions {
            minimap: false,
            ..FlowOptions::default()
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_flow::core::Viewport;
    use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

    #[test]
    fn zoomed_node_graph_keeps_markers_in_scale() -> anyhow::Result<()> {
        let config = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
            .update_from_env();
        let mut snapshotter = Snapshotter::new()?.with_setup(crate::init);
        for (zoom, pan, name) in [
            (0.5, Point::new(30., 42.), "overview"),
            (2., Point::new(-120., -60.), "detail"),
        ] {
            let graph = graph()?;
            let image =
                snapshotter.render(guiraffe_gpui::size(px(560.), px(360.)), move |_, cx| {
                    let state = cx.new(|cx| {
                        FlowState::new(graph, cx)
                            .expect("valid node graph")
                            .options(FlowOptions {
                                controls: false,
                                toolbar: false,
                                minimap: false,
                                fit_on_init: false,
                                ..Default::default()
                            })
                    });
                    state.update(cx, |state, cx| {
                        state
                            .set_viewport(Viewport { zoom, pan }, cx)
                            .expect("valid camera");
                    });
                    state
                })?;
            assert_snapshot(&format!("node-graph/zoom-{name}"), &image, &config)?;
        }
        Ok(())
    }
}
