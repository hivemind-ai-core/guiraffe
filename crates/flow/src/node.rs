//! Retained node entities, with GPUI paint reuse when layout and state match.
use crate::NodeRenderer;
use guiraffe_components::{MarkerPaint, paint_marker};
use guiraffe_core::GuiraffeTheme;
use guiraffe_core::PaintContext;
use guiraffe_flow_core::{
    MarkerShape, Node, NodeFrame, Point as WorldPoint, PortRing, Rect, Scene,
};
use guiraffe_gpui::{prelude::*, *};
use std::rc::Rc;
/// A port's box on screen, relative to its node: the marker's extent, so the hit area
/// follows the shape.
pub(crate) fn handle_bounds(centre: WorldPoint, shape: MarkerShape, zoom: f32) -> Rect {
    let radius = shape.extent(crate::HANDLE_RADIUS) * zoom;
    let centre = centre * zoom;
    Rect::new(
        centre.x - radius,
        centre.y - radius,
        2. * radius,
        2. * radius,
    )
}

/// Which of `node`'s ports have an edge, as bits by handle index (the first 64). Only
/// rings show it, so a node without ring ports costs nothing.
pub(crate) fn connected_ports(scene: &Scene, node: &Node) -> u64 {
    if !node.handles.iter().any(|h| h.ring == PortRing::Ring) {
        return 0;
    }
    let graph = scene.graph();
    let mut mask = 0u64;
    for id in scene.incident_edges(node.id) {
        let Some(edge) = graph.edges.get(id) else {
            continue;
        };
        for end in [&edge.source, &edge.target] {
            if end.node != node.id {
                continue;
            }
            if let Some(index) = node.handles.iter().position(|h| h.id == end.handle)
                && index < 64
            {
                mask |= 1 << index;
            }
        }
    }
    mask
}

pub(crate) struct NodeCard {
    pub node: Node,
    /// Connected ports, from [`connected_ports`].
    pub connected: u64,
    /// The opacity when faded ([`crate::FlowViewport::set_node_emphasis`]).
    pub dimmed: Option<f32>,
    /// The host's live tooltips ([`crate::FlowViewport::set_live_tooltips`]).
    pub tips: Option<crate::LiveTips>,
    pub revision: u64,
    #[cfg(test)]
    pub renders: usize,
    pub zoom: f32,
    pub renderer: Rc<dyn NodeRenderer>,
}
impl Render for NodeCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        render_card(
            &self.node,
            CardLook {
                connected: self.connected,
                dimmed: self.dimmed,
                tips: self.tips.as_ref(),
                inert: false,
            },
            self.zoom,
            self.renderer.as_ref(),
            None,
            window,
            cx,
        )
    }
}

/// How a card is drawn beyond its node: view state from the canvas.
pub(crate) struct CardLook<'a> {
    /// Connected ports, from [`connected_ports`].
    pub connected: u64,
    /// The opacity when faded.
    pub dimmed: Option<f32>,
    pub tips: Option<&'a crate::LiveTips>,
    /// A presentation only ([`node_card`]): no port hover, tooltips or connection state,
    /// so it takes no part in hit testing, and its id is `("flow-ghost", id)` so it never
    /// shares state with the committed node of the same id.
    pub inert: bool,
}

/// The card Flow draws for `node` (frame, the host's `renderer` content and its typed
/// ports) at `zoom`, for a node that need not be in any graph: palettes, paste previews,
/// drag ghosts, templates. It fills its parent, which the caller sizes to
/// `node.size * zoom`. Inert: its ports take no hover or tooltips, so it adds no hitboxes;
/// content from `renderer` stays the renderer's own. For one placed on a canvas, at graph
/// coordinates, see [`crate::FlowViewport::set_ghost_nodes`].
pub fn node_card(
    node: &Node,
    zoom: f32,
    renderer: &dyn NodeRenderer,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_card(
        node,
        CardLook {
            connected: 0,
            dimmed: None,
            tips: None,
            inert: true,
        },
        zoom,
        renderer,
        None,
        window,
        cx,
    )
    .into_any_element()
}

pub(crate) fn render_card(
    node: &Node,
    look: CardLook<'_>,
    zoom: f32,
    renderer: &dyn NodeRenderer,
    style: Option<StyleRefinement>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let CardLook {
        connected,
        dimmed,
        tips,
        inert,
    } = look;
    let theme = GuiraffeTheme::global(cx);
    let surfaces = theme.surfaces();
    let accent = theme.primary_color();
    let radius = theme.default_radius.radius();
    let palette = handle_palette(node, theme);
    // The border of a node is painted over the children of the node, so
    // the handles are children of a frame around the border: the handles
    // are then painted above the border and sit whole on it.
    let frame_id = if inert { "flow-ghost" } else { "flow-node" };
    let mut frame = div().id((frame_id, node.id)).relative().size_full();
    if let Some(style) = style {
        *frame.style() = style;
    }
    if let Some(opacity) = dimmed {
        frame = frame.opacity(opacity);
    }
    let body = div().size_full();
    let body = match node.frame {
        NodeFrame::None => body,
        shape => {
            let body =
                body.bg(surfaces.surface.to_hsla())
                    .border_1()
                    .border_color(if node.selected {
                        accent.to_hsla()
                    } else {
                        surfaces.border.to_hsla()
                    });
            if shape == NodeFrame::Pill {
                body.rounded_full()
            } else {
                body.rounded(px(radius * zoom))
            }
        }
    };
    let mut frame = frame
        .test_support()
        .child(body.child(renderer.render(node, zoom, window, cx)));
    for (index, handle) in node.handles.iter().enumerate() {
        let bounds = handle_bounds(
            handle.position(Rect {
                origin: WorldPoint::default(),
                size: node.size,
            }),
            handle.shape,
            zoom,
        );
        let id = match handle.id.as_str() {
            "in" => SharedString::new_static("handle-in"),
            "out" => SharedString::new_static("handle-out"),
            id => SharedString::from(format!("handle-{id}")),
        };
        let ink = palette
            .as_ref()
            .and_then(|palette| crate::ink::resolve(palette, handle.color))
            .unwrap_or(accent)
            .to_hsla();
        let connected = index < 64 && connected & (1 << index) != 0;
        // The marker is centred on the border of the node; its box is the hit target.
        let port = div()
            .id(id)
            .test_support()
            .absolute()
            .left(px(bounds.origin.x))
            .top(px(bounds.origin.y))
            .size(px(bounds.size.x));
        let port = if handle.shape == MarkerShape::Circle {
            let port = port.rounded_full();
            match handle.ring {
                // Display-only: a hollow ring in the dimmed text colour, whatever its hue
                // and ring, that does not fill on hover, since it takes no connections.
                _ if handle.display_only => port
                    .border_1()
                    .border_color(surfaces.dimmed.to_hsla())
                    .bg(surfaces.surface.to_hsla()),
                PortRing::Dot => port.bg(ink),
                PortRing::Ring if connected => port.bg(ink),
                PortRing::Ring if inert => port
                    .when(zoom >= 1.25, |port| port.border_2())
                    .when(zoom < 1.25, |port| port.border_1())
                    .bg(surfaces.surface.to_hsla())
                    .border_color(ink),
                PortRing::Ring => {
                    let port = if zoom >= 1.25 {
                        port.border_2()
                    } else {
                        port.border_1()
                    };
                    port.bg(surfaces.surface.to_hsla())
                        .border_color(ink)
                        .hover(move |style| style.bg(ink))
                }
            }
        } else {
            // Other shapes through the shared marker painter, with the same rules.
            let width = px(if zoom >= 1.25 { 2. } else { 1. });
            let surface = surfaces.surface.to_hsla();
            let (paint, fills_on_hover) = match handle.ring {
                _ if handle.display_only => (
                    MarkerPaint::hollow(surfaces.dimmed.to_hsla(), px(1.)).with_fill(surface),
                    false,
                ),
                PortRing::Dot => (MarkerPaint::filled(ink), false),
                PortRing::Ring if connected => (MarkerPaint::filled(ink), false),
                PortRing::Ring => (MarkerPaint::hollow(ink, width).with_fill(surface), !inert),
            };
            let facing = handle.facing();
            let paint = paint.facing(guiraffe_geometry::Point::new(facing.x, facing.y));
            let shape = handle.shape;
            let size = px(crate::HANDLE_RADIUS * zoom);
            let mark = canvas(
                |_, _, _| {},
                move |b, _, window, cx| {
                    let paint = if fills_on_hover && b.contains(&window.mouse_position()) {
                        MarkerPaint::filled(ink).facing(paint.facing)
                    } else {
                        paint
                    };
                    paint_marker(
                        &mut PaintContext::new(b, window, cx),
                        b.center(),
                        size,
                        shape,
                        paint,
                    );
                },
            )
            .size_full();
            // The hover style asks for a repaint when the pointer enters or leaves.
            port.when(fills_on_hover, |port| port.hover(|style| style))
                .child(mark)
        };
        if inert {
            frame = frame.child(port);
            continue;
        }
        let port = match (tips, &handle.tooltip) {
            // The host's live tooltip, asked for when the tooltip opens; the static text
            // when it has none for this port.
            (Some(tips), fallback) => {
                let tips = tips.clone();
                let target = crate::TipTarget::Port(guiraffe_flow_core::Endpoint::new(
                    node.id,
                    handle.id.clone(),
                ));
                let fallback = fallback
                    .as_ref()
                    .map(|tip| SharedString::from(tip.as_str().to_owned()));
                port.tooltip(move |window, cx| {
                    if let Some(readout) = tips(&target, cx) {
                        return readout.view();
                    }
                    match &fallback {
                        Some(tip) => guiraffe_components::tooltip::Tooltip::new(tip.clone())
                            .build(window, cx),
                        None => cx.new(|_| EmptyView).into(),
                    }
                })
                .into_any_element()
            }
            (None, Some(tip)) => {
                let tip = SharedString::from(tip.as_str().to_owned());
                port.tooltip(move |window, cx| {
                    guiraffe_components::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .into_any_element()
            }
            (None, None) => port.into_any_element(),
        };
        frame = frame.child(port);
    }
    frame
}

/// The palette, resolved only for a node with a coloured port.
fn handle_palette(node: &Node, theme: &GuiraffeTheme) -> Option<crate::ink::Palette> {
    node.handles
        .iter()
        .any(|h| h.color.is_some())
        .then(|| crate::ink::palette(theme))
}
