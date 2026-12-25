//! Port shapes (#285): a port's marker can be a circle, square, diamond or triangle, filled
//! or hollow; its hit area (the painted box and the connection pick) follows the shape.

use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_flow::{
    FlowOptions, FlowState,
    core::{
        Edge, Editor, Graph, Handle, HandleKind, MarkerShape, Node, NodeEmphasis, Point, PortRing,
        Side,
    },
};
use guiraffe_gpui::{
    Entity, TestAppContext, VisualTestContext, point, px, size, test::TestWindowExt,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// A source with one output per shape (filled), and a sink with one input per shape (hollow).
pub fn graph() -> Graph {
    let names = ["circle", "square", "diamond", "triangle"];
    let mut source = Node::new(1, "Source", Point::new(40., 40.));
    source.size = Point::new(140., 160.);
    let mut sink = Node::new(2, "Sink", Point::new(340., 40.));
    sink.size = Point::new(140., 160.);
    let port = |name: &str, kind, side, i: usize, shape| Handle {
        offset: 0.2 + 0.2 * i as f32,
        ..Handle::new(name, kind, side).with_shape(shape)
    };
    source.handles = MarkerShape::ALL
        .into_iter()
        .enumerate()
        .map(|(i, shape)| port(names[i], HandleKind::Source, Side::Right, i, shape))
        .collect::<Vec<_>>()
        .into();
    sink.handles = MarkerShape::ALL
        .into_iter()
        .enumerate()
        .map(|(i, shape)| {
            port(names[i], HandleKind::Target, Side::Left, i, shape).with_ring(PortRing::Ring)
        })
        .collect::<Vec<_>>()
        .into();
    Graph::from_parts([source, sink], []).unwrap_or_else(|e| panic!("{e:?}"))
}

pub fn options() -> FlowOptions {
    FlowOptions {
        toolbar: false,
        minimap: false,
        controls: false,
        fit_on_init: false,
        ..FlowOptions::default()
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<FlowState>, &mut VisualTestContext) {
    cx.update(guiraffe_components::kit::init);
    let (view, vcx) = cx.add_window_view(|_, cx| {
        FlowState::new(graph(), cx)
            .unwrap_or_else(|e| panic!("{e:?}"))
            .options(options())
    });
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    (view, vcx)
}

#[guiraffe_gpui::test]
fn a_ports_painted_box_is_its_shapes_extent(cx: &mut TestAppContext) {
    let (_view, vcx) = open(cx);
    vcx.update(|window, _| {
        let mut side = |port: &str| {
            let b = window
                .within(("flow-node", 1u64))
                .find(guiraffe_gpui::SharedString::from(format!("handle-{port}")))
                .bounds();
            assert!((b.size.width - b.size.height).abs() < px(0.01));
            b.size.width.as_f32()
        };
        for (port, shape) in [
            ("circle", MarkerShape::Circle),
            ("square", MarkerShape::Square),
            ("diamond", MarkerShape::Diamond),
            ("triangle", MarkerShape::Triangle),
        ] {
            let expected = 2. * shape.extent(5.);
            assert!(
                (side(port) - expected).abs() <= 0.5,
                "{port}: {} != {expected}",
                side(port)
            );
        }
        assert!(side("diamond") > side("circle"));
        assert!(side("square") < side("circle"));
    });
}

/// A drag that starts just beyond the circle's pick radius but inside the diamond's starts
/// a connection only from the diamond: the pick follows the shape, not a fixed radius.
#[guiraffe_gpui::test]
fn the_connection_pick_follows_the_shape(cx: &mut TestAppContext) {
    let (view, vcx) = open(cx);
    let connect = |vcx: &mut VisualTestContext, from: &str, dx: f32| {
        vcx.update(|window, cx| {
            let flow = view.read(cx);
            let a = flow
                .port_anchor(1, from, cx)
                .unwrap_or_else(|| panic!("anchor {from}"));
            let b = flow
                .port_anchor(2, from, cx)
                .unwrap_or_else(|| panic!("anchor {from}"));
            let start = point(a.position.x + px(dx), a.position.y);
            window.drag(start, b.position, cx);
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| view.read(cx).graph().edges.len())
    };
    // The pick size at zoom 1 is 9: the circle reaches 9, the diamond 11.7.
    assert_eq!(connect(vcx, "circle", 10.5), 0, "outside the circle");
    assert_eq!(
        connect(vcx, "diamond", 10.5),
        1,
        "inside the diamond's point"
    );
    // The triangle points out of the node: its tip reaches further than its back.
    assert_eq!(connect(vcx, "triangle", 12.), 2, "the tip");
    // Its back is flat 6.3 behind the centre at this pick size: a press 8 behind (which a
    // circle of the same size would take) misses it and starts no connection.
    assert_eq!(connect(vcx, "triangle", -8.), 2, "the back misses");
}

#[test]
fn port_shapes_and_dimmed_nodes_golden() -> anyhow::Result<()> {
    // The shapes, an edge between the diamonds, and a third node faded by a focus on the
    // other two (as a hovered signal path would).
    let mut graph = graph();
    let mut muted = Node::new(3, "Muted", Point::new(190., 230.));
    muted.size = Point::new(140., 50.);
    graph.nodes.insert(3, muted);
    let mut edge = Edge::new(1, 1, 2);
    edge.source.handle = "diamond".into();
    edge.target.handle = "diamond".into();
    graph.edges.insert(1, edge);
    let editor = Editor::new(graph)?;
    let config = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "port-shapes-light"),
        (Scheme::Dark, "port-shapes-dark"),
    ] {
        let editor = editor.clone();
        let image = Snapshotter::new()?
            .with_setup(move |cx| {
                guiraffe_components::kit::init(cx);
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
            })
            .render(size(px(520.), px(300.)), move |_, cx| {
                guiraffe_gpui::AppContext::new(cx, |cx| {
                    let mut flow = FlowState::from_editor(editor, cx).options(options());
                    flow.set_node_emphasis(NodeEmphasis::Focus([1, 2].into()), cx);
                    flow
                })
            })?;
        assert_snapshot(name, &image, &config)?;
    }
    Ok(())
}
