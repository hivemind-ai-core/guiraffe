//! Display-only ports (#197): shown, but they start no connection, take no drop and are
//! never an open input; their anchors say so for hosts hit-testing their own cable drops.

use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_flow::{
    FlowOptions, FlowState,
    core::{Editor, Graph, Handle, HandleKind, Node, Point, PortRing, Side},
};
use guiraffe_gpui::{Entity, TestAppContext, VisualTestContext, size, test::TestWindowExt};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// An oscillator feeding an envelope whose voice gate, `notes`, is display-only; the
/// envelope's own output `trig` is display-only too.
fn graph() -> Graph {
    let mut envelope = Node::new(2, "Envelope", Point::new(320., 80.));
    envelope.handles = vec![
        Handle {
            offset: 0.3,
            ..Handle::new("in", HandleKind::Target, Side::Left)
        },
        Handle {
            offset: 0.7,
            ..Handle::new("notes", HandleKind::Target, Side::Left)
        }
        .with_ring(PortRing::Ring)
        .with_tooltip("Gated by the voice's notes")
        .display_only(true),
        Handle::new("out", HandleKind::Source, Side::Right),
        Handle::new("trig", HandleKind::Source, Side::Bottom).display_only(true),
    ]
    .into();
    Graph::from_parts([Node::new(1, "Osc", Point::new(40., 80.)), envelope], [])
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn options() -> FlowOptions {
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

fn drag(view: &Entity<FlowState>, vcx: &mut VisualTestContext, from: (u64, &str), to: (u64, &str)) {
    vcx.update(|window, cx| {
        let anchor = |(node, port): (u64, &str)| {
            view.read(cx)
                .port_anchor(node, port, cx)
                .unwrap_or_else(|| panic!("anchor {node}/{port}"))
        };
        let (from, to) = (anchor(from).position, anchor(to).position);
        window.drag(from, to, cx);
    });
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn a_cable_dropped_on_a_display_only_port_is_refused(cx: &mut TestAppContext) {
    let (view, vcx) = open(cx);
    drag(&view, vcx, (1, "out"), (2, "notes"));
    vcx.update(|_, cx| {
        let flow = view.read(cx);
        assert!(
            flow.graph().edges.is_empty(),
            "no edge to the display-only port"
        );
        assert_eq!(
            flow.last_error(),
            None,
            "the drop is not an error, just not a port"
        );
    });
    // The connectable input next to it still takes the drop.
    drag(&view, vcx, (1, "out"), (2, "in"));
    vcx.update(|_, cx| {
        let flow = view.read(cx);
        assert_eq!(flow.graph().edges.len(), 1);
        let edge = flow
            .graph()
            .edges
            .values()
            .next()
            .unwrap_or_else(|| panic!("edge"));
        assert_eq!(edge.target.handle, "in");
        assert_eq!(
            flow.graph().open_inputs(2).count(),
            0,
            "notes is never open"
        );
    });
}

#[guiraffe_gpui::test]
fn a_display_only_port_starts_no_connection(cx: &mut TestAppContext) {
    let (view, vcx) = open(cx);
    drag(&view, vcx, (2, "trig"), (1, "in"));
    vcx.update(|_, cx| {
        let flow = view.read(cx);
        assert!(
            flow.graph().edges.is_empty(),
            "no edge from the display-only port"
        );
    });
}

#[guiraffe_gpui::test]
fn anchors_say_whether_a_port_is_connectable(cx: &mut TestAppContext) {
    let (view, vcx) = open(cx);
    vcx.update(|window, cx| {
        let flow = view.read(cx);
        for (port, connectable) in [("in", true), ("notes", false), ("trig", false)] {
            let anchor = flow
                .port_anchor(2, port, cx)
                .unwrap_or_else(|| panic!("anchor {port}"));
            assert_eq!(anchor.connectable, connectable, "{port}");
        }
        // The port is painted where its anchor is, with its hit target and tooltip.
        let painted = window
            .within(("flow-node", 2u64))
            .find("handle-notes")
            .bounds();
        let anchor = flow
            .port_anchor(2, "notes", cx)
            .unwrap_or_else(|| panic!("anchor"));
        let delta = painted.center() - anchor.position;
        assert!(
            f32::from(delta.x).abs() <= 0.5 && f32::from(delta.y).abs() <= 0.5,
            "painted {:?}, anchor {:?}",
            painted.center(),
            anchor.position
        );
    });
}

#[test]
fn display_only_ports_are_drawn_muted_in_both_schemes() -> anyhow::Result<()> {
    let editor = Editor::new(graph())?;
    let config = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "display-ports-light"),
        (Scheme::Dark, "display-ports-dark"),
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
            .render(
                size(guiraffe_gpui::px(560.), guiraffe_gpui::px(240.)),
                move |_, cx| {
                    guiraffe_gpui::AppContext::new(cx, |cx| {
                        FlowState::from_editor(editor, cx).options(options())
                    })
                },
            )?;
        assert_snapshot(name, &image, &config)?;
    }
    Ok(())
}
