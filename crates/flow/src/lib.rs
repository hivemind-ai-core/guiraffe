//! Retained GPUI flow canvas. Model and geometry live in `guiraffe-flow-core`.
//!
//! ```ignore
//! ui! { FlowCanvas(&state) }
//! ```
mod bus;
mod gesture;
mod ink;
mod interaction;
mod node;
mod paint;
mod routes;
mod state;
pub use bus::{FlowAction, FlowOutcome, action_names};
pub use gesture::FlowGesture;
pub use node::node_card;
pub use state::{FlowCanvas, FlowState};
/// Compatibility name for the state/view host. New compositions can use FlowCanvas.
pub type Flow = FlowState;
#[cfg(test)]
mod tests;
use core::{ConnectionValidator, FlowError, Graph, Node, Point as WorldPoint, Viewport, Visible};
use guiraffe_components::gesture::{Click, Drag as GestureDrag, GestureExt, GestureStep, Gestures};
use guiraffe_components::kit::Sizable as _;
use guiraffe_core::{ColorName, GuiraffeTheme, Size, protocol::Source};
pub use guiraffe_flow_core as core;
use guiraffe_gpui::{prelude::*, *};
pub use interaction::{Gesture, Interaction};
pub use routes::{
    EdgeHit, EdgeRouteGeometryChanged, EdgeRouteRevision, EdgeRouteUpdate, PaintedEdgeCenterline,
};
use std::collections::BTreeMap;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The radius of a handle dot, in screen pixels.
///
/// The dots are ten pixels wide, so their edge is five pixels from their
/// centre. An edge ends at that edge: the arrow of an edge has its tip
/// there, and the dot is painted above the edge, so the edge is seen to
/// stop at the dot and not to run into the node.
pub(crate) const HANDLE_RADIUS: f32 = 5.;

/// What a live tooltip is asked for: a port, or the edge under the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TipTarget {
    Port(core::Endpoint),
    Edge(core::EdgeId),
}

/// The host's live tooltips: the readout for a hovered target, or `None` for none (a port
/// then shows its static [`core::Handle::tooltip`], if any).
pub(crate) type LiveTips =
    Rc<dyn Fn(&TipTarget, &mut App) -> Option<guiraffe_components::AnyReadout>>;

/// The edge under the pointer, for its tooltip zone.
struct TipEdge {
    edge: core::EdgeId,
    /// The window point the zone is centred on.
    at: Point<Pixels>,
    /// The host's readout, asked for once when the pointer reached this edge.
    readout: Option<guiraffe_components::AnyReadout>,
    /// The scene and camera it was picked in: if either changes, the edge may have moved
    /// from under the pointer, so the zone goes until the pointer moves again.
    scene: usize,
    viewport: Viewport,
}

/// The side of the hit zone that carries an edge's tooltip, in pixels, centred on the
/// pointer where it is over the edge.
const EDGE_TIP_ZONE: f32 = 12.;

/// Custom content is laid out within the node's scaled frame. Renderers receive
/// zoom explicitly so they can scale typography and internal spacing too.
pub trait NodeRenderer: 'static {
    fn render(&self, node: &Node, zoom: f32, window: &mut Window, cx: &mut App) -> AnyElement;
}
pub struct DefaultNodeRenderer;
impl NodeRenderer for DefaultNodeRenderer {
    fn render(&self, node: &Node, zoom: f32, _: &mut Window, cx: &mut App) -> AnyElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .text_size(px(Size::Sm.font_size()
                * GuiraffeTheme::global(cx).scale
                * zoom))
            .text_color(GuiraffeTheme::global(cx).surfaces().text.to_hsla())
            .child(SharedString::from(node.label()))
            .into_any_element()
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    Dots,
    Lines,
    Cross,
    None,
}
/// How the background grid is drawn (#160).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridStyle {
    /// A theme palette colour; `None` is the theme's border colour.
    pub color: Option<ColorName>,
    /// The grid step in world units; `None` follows the snap grid (20 without one).
    pub step: Option<f32>,
    /// The size of a dot of [`Background::Dots`], in pixels.
    pub dot: f32,
}
impl GridStyle {
    /// The default dot size.
    pub const DOT: f32 = 1.2;
}
impl Default for GridStyle {
    fn default() -> Self {
        Self {
            color: None,
            step: None,
            dot: Self::DOT,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct FlowOptions {
    pub background: Background,
    /// The background grid's colour, step and dot size.
    pub grid: GridStyle,
    pub minimap: bool,
    pub controls: bool,
    pub toolbar: bool,
    pub snap_grid: Option<f32>,
    /// Fit once after the first nonempty layout, unless a camera is explicitly set.
    pub fit_on_init: bool,
    /// Draw the overview (node regions, no cards or edges) instead of cards when more than
    /// [`OVERVIEW_MIN_VISIBLE_NODES`] nodes are in view and the tallest of them would be
    /// shorter than this many pixels on screen, too small to read. `0.` keeps cards at any
    /// zoom. Graphs of 4,096 nodes or more also switch on density at zoom 0.10 or less.
    pub overview_card_height: f32,
    /// The opacity of a node faded by [`FlowViewport::set_node_emphasis`], 0 to 1.
    pub dimmed_node_opacity: f32,
    /// The opacity of ghost nodes ([`FlowViewport::set_ghost_nodes`]), 0 to 1.
    pub ghost_node_opacity: f32,
}
/// Fewer visible nodes than this always draw as cards, however far out the camera is.
pub const OVERVIEW_MIN_VISIBLE_NODES: usize = 256;
impl Default for FlowOptions {
    fn default() -> Self {
        Self {
            background: Background::Dots,
            grid: GridStyle::default(),
            minimap: true,
            controls: true,
            toolbar: true,
            snap_grid: Some(20.),
            fit_on_init: true,
            overview_card_height: 16.,
            dimmed_node_opacity: 0.3,
            ghost_node_opacity: 1.0,
        }
    }
}
#[derive(Clone, Debug)]
pub enum FlowEvent {
    Changed,
    /// The selected nodes or edges changed, by `source`: [`Source::Pointer`] or
    /// [`Source::Keyboard`] for input on the canvas, the caller's for
    /// [`FlowState::set_selection`], the dispatch's for the bus `select` action.
    SelectionChanged {
        source: Source,
    },
    ViewportChanged(Viewport),
    Error(FlowError),
}
/// UI entity. Use `edit` to mutate the document so caches and history stay coherent.
pub struct FlowViewport {
    interaction: Interaction,
    options: FlowOptions,
    renderer: Rc<dyn NodeRenderer>,
    default_renderer: bool,
    validator: Option<Rc<dyn ConnectionValidator>>,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    visible: Visible,
    visible_counts: (usize, usize),
    meshes: Rc<RefCell<paint::MeshCache>>,
    last_error: Option<FlowError>,
    nodes: BTreeMap<core::NodeId, Entity<node::NodeCard>>,
    /// Presentation-only nodes drawn above the graph (see [`FlowViewport::set_ghost_nodes`]).
    ghosts: Vec<Node>,
    /// Which nodes are drawn faded (view state; see [`FlowViewport::set_node_emphasis`]).
    emphasis: core::NodeEmphasis,
    /// The host's live tooltips; `None` costs nothing (no edge hover tracking).
    tips: Option<LiveTips>,
    /// The edge under the pointer and the window point its tooltip zone is centred on.
    tip_edge: Option<TipEdge>,
    /// Start of the animated-edge clock (app/executor time, so tests are deterministic).
    anim_epoch: Option<std::time::Instant>,
    model: Option<WeakEntity<FlowState>>,
    gesture_view: Entity<FlowGesture>,
    camera: Rc<Cell<Viewport>>,
    counts: Rc<Cell<(usize, usize)>>,
    first_fit: Rc<Cell<bool>>,
    index_job: Option<(std::sync::Arc<core::Scene>, core::LayoutCancellation)>,
    camera_explicit: Cell<bool>,
    /// The source a selection change in [`FlowViewport::publish`] is tagged with.
    selection_source: Source,
    /// The canvas's left-button gesture (pan, move, box, connect).
    gestures: Gestures<()>,
    /// The minimap's: press or drag pans to the point.
    minimap: Gestures<()>,
    config: Rc<RefCell<Option<state::Config>>>,
    theme_cache: Option<Rc<GuiraffeTheme>>,
    ordered_ids: Vec<core::NodeId>,
    layout_preview: Option<std::sync::Arc<core::Scene>>,
    /// A host preview (`set_preview`) and the scene it shows; rebuilt when the document
    /// changes, and kept through gestures until the host clears it.
    patch_preview: Option<(
        std::sync::Arc<core::GraphPatch>,
        std::sync::Arc<core::Scene>,
    )>,
    order_scene: Option<std::sync::Arc<core::Scene>>,
    order_selection: Option<std::sync::Arc<std::collections::BTreeSet<core::NodeId>>>,
    last_query_ids: Vec<core::NodeId>,
    /// What the last paint drew anchors from: see [`FlowViewport::port_anchor`].
    anchors: Rc<Cell<Option<AnchorFrame>>>,
    committed_routes: core::EdgeRoutes,
    preview_routes: core::EdgeRoutes,
    route_revision: EdgeRouteRevision,
    routed_picking: bool,
    painted_routes: Rc<RefCell<Option<routes::PaintedRoutes>>>,
    route_scratch: RefCell<routes::RouteScratch>,
    #[cfg(test)]
    renders: usize,
}

/// What node and port positions on screen follow from, as the canvas last painted them:
/// its window bounds, the camera, the scene drawn and any drag preview. When any of it
/// changes, the anchors may have moved.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AnchorFrame {
    bounds: Bounds<Pixels>,
    viewport: Viewport,
    /// The scene painted, by address.
    scene: usize,
    /// A drag in progress: its origins and axis locks, by address, how far it moved,
    /// whether Shift locks it to the dominant axis, and the snap grid. Everything the
    /// painted drag preview follows from.
    drag: Option<(usize, usize, WorldPoint, bool, Option<f32>)>,
}

/// Emitted, at most once per frame, when node or port positions on screen may have moved:
/// a pan, a zoom, a resize of the canvas, a node move or a layout change. A repaint that
/// moved nothing emits nothing. Query the new positions with
/// [`FlowViewport::node_bounds`] and [`FlowViewport::port_anchor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorsMoved;

impl EventEmitter<AnchorsMoved> for FlowViewport {}

/// Where a port is on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortAnchor {
    /// The port's centre in window coordinates, where its edges start. Off the canvas for
    /// a port scrolled out of view.
    pub position: Point<Pixels>,
    /// The side of its node the port is on; edges leave it along [`core::Side::direction`].
    pub side: core::Side,
    /// Whether the position lies on the canvas.
    pub visible: bool,
    /// Whether the port takes connections: false for a
    /// [`display_only`](core::Handle::display_only) port. Hosts hit-testing their own cable
    /// drops skip ports that are not connectable.
    pub connectable: bool,
}
struct Stamp {
    scene: std::sync::Arc<core::Scene>,
    nodes: std::sync::Arc<std::collections::BTreeSet<core::NodeId>>,
    edges: std::sync::Arc<std::collections::BTreeSet<core::EdgeId>>,
    viewport: Viewport,
    gesture: Option<Gesture>,
    route_gesture: bool,
    error: Option<FlowError>,
}
impl EventEmitter<FlowEvent> for FlowViewport {}
impl EventEmitter<EdgeRouteGeometryChanged> for FlowViewport {}
impl Drop for FlowViewport {
    fn drop(&mut self) {
        if let Some((_, cancel)) = self.index_job.take() {
            cancel.cancel();
        }
    }
}
/// Whether the tallest of `nodes` is shorter than `min_height` screen pixels at `zoom`.
fn cards_illegible(graph: &Graph, nodes: &[core::NodeId], zoom: f32, min_height: f32) -> bool {
    let tallest = nodes
        .iter()
        .filter_map(|id| graph.nodes.get(id))
        .map(|node| node.size.y)
        .fold(0f32, f32::max);
    tallest > 0. && tallest * zoom < min_height
}
fn editor_for_view(graph: Graph) -> Result<core::Editor, FlowError> {
    const STAGED_SCENE_THRESHOLD: usize = 4_096;
    if graph.nodes.len().max(graph.edges.len()) >= STAGED_SCENE_THRESHOLD {
        core::Editor::new_deferred(graph)
    } else {
        core::Editor::new(graph)
    }
}
impl FlowViewport {
    pub fn new(graph: Graph, cx: &mut Context<Self>) -> Result<Self, FlowError> {
        Ok(Self::from_editor(editor_for_view(graph)?, None, cx))
    }
    fn from_editor(
        editor: core::Editor,
        model: Option<WeakEntity<FlowState>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scene = editor.scene_shared();
        let gesture_view = cx.new(|_| FlowGesture {
            scene,
            gesture: None,
            viewport: Viewport::default(),
        });
        Self {
            interaction: Interaction::from_editor(editor),
            gesture_view,
            options: FlowOptions::default(),
            renderer: Rc::new(DefaultNodeRenderer),
            default_renderer: true,
            validator: None,
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            visible: Visible::default(),
            visible_counts: (0, 0),
            meshes: Rc::new(RefCell::new(paint::MeshCache::default())),
            last_error: None,
            nodes: BTreeMap::new(),
            anim_epoch: None,
            model,
            camera: Rc::new(Cell::new(Viewport::default())),
            counts: Rc::new(Cell::new((0, 0))),
            first_fit: Rc::new(Cell::new(true)),
            index_job: None,
            camera_explicit: Cell::new(false),
            selection_source: Source::Pointer,
            gestures: {
                let view = cx.weak_entity();
                Gestures::new(0.)
                    .only(MouseButton::Left)
                    .on_step(move |step, window, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| this.canvas_step(step, window, cx));
                        }
                    })
            },
            minimap: {
                let view = cx.weak_entity();
                Gestures::new(0.)
                    .only(MouseButton::Left)
                    .on_step(move |step, window, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| this.minimap_step(step, window, cx));
                        }
                    })
            },
            config: Rc::new(RefCell::new(None)),
            theme_cache: None,
            ordered_ids: Vec::new(),
            layout_preview: None,
            patch_preview: None,
            ghosts: Vec::new(),
            order_scene: None,
            order_selection: None,
            last_query_ids: Vec::new(),
            anchors: Rc::new(Cell::new(None)),
            committed_routes: core::EdgeRoutes::default(),
            preview_routes: core::EdgeRoutes::default(),
            route_revision: EdgeRouteRevision {
                canvas: cx.entity_id(),
                document: 0,
                preview: 0,
            },
            routed_picking: false,
            painted_routes: Rc::new(RefCell::new(None)),
            route_scratch: RefCell::default(),
            emphasis: core::NodeEmphasis::None,
            tips: None,
            tip_edge: None,
            #[cfg(test)]
            renders: 0,
        }
    }
    fn prepare_indexes(&mut self, cx: &mut Context<Self>) {
        use std::sync::Arc;
        let scene = self.interaction.editor.scene_shared();
        if !scene.index_pending()
            || self
                .index_job
                .as_ref()
                .is_some_and(|(active, _)| Arc::ptr_eq(active, &scene))
        {
            return;
        }
        if let Some((_, stale)) = self.index_job.take() {
            stale.cancel();
        }
        let cancel = core::LayoutCancellation::default();
        self.index_job = Some((scene.clone(), cancel.clone()));
        cx.spawn(async move |view, cx| {
            let worker_scene = scene.clone();
            let worker_cancel = cancel.clone();
            let done = cx
                .background_executor()
                .spawn(async move { worker_scene.prepare_indexes(&worker_cancel) })
                .await;
            if done.is_ok() && cancel.check().is_ok() {
                let _ = view.update(cx, |this, cx| {
                    if Arc::ptr_eq(&scene, &this.interaction.editor.scene_shared()) {
                        this.index_job = None;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn cancel_stale_indexes(&mut self) {
        if self.index_job.as_ref().is_some_and(|(scene, _)| {
            !std::sync::Arc::ptr_eq(scene, &self.interaction.editor.scene_shared())
        }) && let Some((_, cancel)) = self.index_job.take()
        {
            cancel.cancel();
        }
    }

    pub fn options(mut self, options: FlowOptions) -> Self {
        self.first_fit.set(options.fit_on_init);
        self.interaction.grid = options.snap_grid;
        self.options = options;
        self
    }
    pub fn node_renderer(mut self, renderer: impl NodeRenderer) -> Self {
        self.renderer = Rc::new(renderer);
        self.default_renderer = false;
        self
    }
    /// Configure structural connection rules, including self-loops and parallel edges.
    pub fn connection_policy(mut self, policy: core::ConnectionPolicy) -> Self {
        self.interaction.editor.policy = policy;
        self
    }
    /// Live node selection, independent of document serialization and undo/redo.
    pub fn selected_nodes(&self) -> &std::collections::BTreeSet<core::NodeId> {
        self.interaction.editor.selected_nodes()
    }
    /// Live edge selection, independent of document serialization and undo/redo.
    pub fn selected_edges(&self) -> &std::collections::BTreeSet<core::EdgeId> {
        self.interaction.editor.selected_edges()
    }
    pub fn connection_validator(mut self, validator: impl ConnectionValidator + 'static) -> Self {
        self.validator = Some(Rc::new(validator));
        self
    }
    pub fn graph(&self) -> &Graph {
        self.interaction.editor.graph()
    }

    /// Opt in to visible edge picking and geometry change events before the first
    /// route is available. Installing a host route also enables this mode.
    pub fn enable_edge_routing(&mut self, cx: &mut Context<Self>) {
        if !self.routed_picking {
            self.routed_picking = true;
            cx.notify();
        }
    }

    /// Capture this with world anchors before starting background routing.
    pub fn edge_route_revision(&self) -> EdgeRouteRevision {
        self.route_revision
    }

    /// Current displayed port position in world space, including drag and patch offsets.
    /// For committed routes, read the corresponding port in [Self::graph].
    pub fn edge_route_anchor(&self, port: &core::Endpoint) -> Option<WorldPoint> {
        let (_, handle) = self.display_graph().handle(port).ok()?;
        Some(handle.position(self.node_world_bounds(port.node)?))
    }

    /// Publish an atomic route update without changing edge identity or history.
    /// Stale revisions fail before any change, including a preview clear.
    pub fn update_edge_routes(
        &mut self,
        revision: EdgeRouteRevision,
        update: EdgeRouteUpdate<'_>,
        cx: &mut Context<Self>,
    ) -> Result<bool, FlowError> {
        let document_only = matches!(
            &update,
            EdgeRouteUpdate::Committed {
                clear_preview: false,
                ..
            }
        );
        if revision.canvas != self.route_revision.canvas
            || revision.document != self.route_revision.document
            || (!document_only && revision.preview != self.route_revision.preview)
        {
            return Err(FlowError::Rejected("Edge route geometry changed".into()));
        }
        let changed = match update {
            EdgeRouteUpdate::Committed {
                changes,
                clear_preview,
            } => {
                let changed = self.committed_routes.apply(
                    self.interaction.editor.graph(),
                    changes,
                    |_| None,
                )?;
                if clear_preview {
                    self.clear_route_preview() || changed
                } else {
                    changed
                }
            }
            EdgeRouteUpdate::Preview(changes) => {
                let scene = self.display_scene();
                let interaction = &self.interaction;
                self.preview_routes
                    .apply(scene.graph(), changes, |id| interaction.preview(id))?
            }
            EdgeRouteUpdate::ClearPreview => self.clear_route_preview(),
        };
        if changed {
            self.routed_picking = true;
            cx.notify();
        }
        Ok(changed)
    }

    /// Pick the visible edge at a window position using the last painted frame.
    pub fn edge_at(&self, at: Point<Pixels>) -> Option<EdgeHit> {
        self.painted_routes
            .borrow()
            .as_ref()?
            .hit(at, &mut self.route_scratch.borrow_mut())
    }

    /// Pick an edge and retain its resolved centerline from the last canvas paint.
    /// The window position and pick policy are the same as for [Self::edge_at].
    pub fn edge_centerline_at(&self, at: Point<Pixels>) -> Option<PaintedEdgeCenterline> {
        self.painted_routes
            .borrow()
            .as_ref()?
            .centerline(at, &mut self.route_scratch.borrow_mut())
    }

    /// Check the sampled edge's endpoints, centerline and paint context against
    /// the latest canvas paint. This checks that occurrence without picking again.
    pub fn edge_centerline_is_current(&self, sample: &PaintedEdgeCenterline) -> bool {
        self.painted_routes
            .borrow()
            .as_ref()
            .is_some_and(|painted| painted.centerline_is_current(sample))
    }

    fn document_edge_at(&self, at: Point<Pixels>) -> Option<core::EdgeId> {
        let hit = self.edge_at(at)?;
        let painted = self.painted_routes.borrow();
        let frame = &painted.as_ref()?.frame;
        if !std::sync::Arc::ptr_eq(&frame.scene, &self.display_scene())
            || frame
                .patch
                .as_ref()
                .is_some_and(|patch| patch.hidden.contains(&hit.edge))
        {
            return None;
        }
        let shown = frame.scene.graph().edges.get(&hit.edge)?;
        let document = self.graph().edges.get(&hit.edge)?;
        (shown.source == document.source && shown.target == document.target).then_some(hit.edge)
    }
    /// Last paint stage wall times in microseconds: grid, edges, minimap.
    pub fn paint_timings(&self) -> (u128, u128, u128) {
        self.meshes.borrow().timings
    }
    /// Node and edge counts admitted by the last viewport query, including drag previews.
    pub fn visible_counts(&self) -> (usize, usize) {
        self.visible_counts
    }
    /// The screen bounds of node `id` in window coordinates, as last painted: after pan and
    /// zoom, at a dragged node's preview position. `None` for an unknown node or before the
    /// first paint. Allocates nothing.
    pub fn node_bounds(&self, id: core::NodeId) -> Option<Bounds<Pixels>> {
        let frame = self.anchors.get()?;
        let rect = self.node_world_bounds(id)?;
        let origin = frame.viewport.screen(rect.origin);
        Some(Bounds {
            origin: frame.bounds.origin + point(px(origin.x), px(origin.y)),
            size: size(
                px(rect.size.x * frame.viewport.zoom),
                px(rect.size.y * frame.viewport.zoom),
            ),
        })
    }

    /// Where port `port` of node `node` is on screen, in window coordinates, as last painted,
    /// from the same geometry the edges are routed from. `None` for an unknown node or port,
    /// or before the first paint. Allocates nothing.
    pub fn port_anchor(&self, node: core::NodeId, port: &str) -> Option<PortAnchor> {
        let frame = self.anchors.get()?;
        let rect = self.node_world_bounds(node)?;
        let graph = self.display_graph();
        let handle = graph
            .nodes
            .get(&node)?
            .handles
            .iter()
            .find(|handle| handle.id.as_ref() == port)?;
        let world = frame.viewport.screen(handle.position(rect));
        let position = frame.bounds.origin + point(px(world.x), px(world.y));
        Some(PortAnchor {
            position,
            side: handle.side,
            visible: frame.bounds.contains(&position),
            connectable: handle.connectable(),
        })
    }

    /// The graph the canvas draws: a layout preview while one is shown.
    fn display_graph(&self) -> &Graph {
        match (&self.layout_preview, &self.patch_preview) {
            (Some(preview), _) | (None, Some((_, preview))) => preview.graph(),
            (None, None) => self.interaction.editor.graph(),
        }
    }

    /// The scene the canvas draws: a layout preview while one is shown, else the host's
    /// preview, else the document.
    fn display_scene(&self) -> std::sync::Arc<core::Scene> {
        self.layout_preview
            .clone()
            .or_else(|| self.patch_preview.as_ref().map(|(_, scene)| scene.clone()))
            .unwrap_or_else(|| self.interaction.editor.scene_shared())
    }

    /// Shows the graph with `patch` applied, or the document again for `None`, without
    /// editing it: no history entry or document change event, and a gesture in progress carries on. The
    /// preview follows later edits until it is cleared. Hosts that enable edge routing
    /// pick the displayed edge geometry. Fails, leaving the current preview, for a patch that does not
    /// apply (see [`core::GraphPatch::apply`]).
    pub fn set_preview(
        &mut self,
        patch: Option<core::GraphPatch>,
        cx: &mut Context<Self>,
    ) -> Result<(), FlowError> {
        if patch.as_ref().filter(|patch| !patch.is_empty()) == self.preview() {
            return Ok(());
        }
        let next = match patch {
            Some(patch) if !patch.is_empty() => {
                let graph = patch.apply(self.interaction.editor.graph())?;
                let scene = std::sync::Arc::new(core::Scene::new(graph)?);
                Some((std::sync::Arc::new(patch), scene))
            }
            _ => None,
        };
        self.patch_preview = next;
        if self.patch_preview.is_none() {
            self.clear_route_preview();
        } else {
            let scene = self.display_scene();
            let interaction = &self.interaction;
            self.preview_routes
                .retain_matching_at(scene.graph(), |id| interaction.preview(id));
        }
        self.route_geometry_changed(false, cx);
        cx.notify();
        Ok(())
    }

    /// The host preview shown, if any.
    pub fn preview(&self) -> Option<&core::GraphPatch> {
        self.patch_preview.as_ref().map(|(patch, _)| patch.as_ref())
    }

    /// Re-applies the host preview to the current document; drops it if it no longer applies.
    pub(crate) fn refresh_patch_preview(&mut self) {
        let Some((patch, _)) = self.patch_preview.take() else {
            return;
        };
        self.patch_preview = patch
            .apply(self.interaction.editor.graph())
            .and_then(core::Scene::new)
            .ok()
            .map(|scene| (patch, std::sync::Arc::new(scene)));
    }

    /// The current displayed world rectangle of a node, including preview offsets.
    pub fn node_world_bounds(&self, id: core::NodeId) -> Option<core::Rect> {
        let node = self.display_graph().nodes.get(&id)?;
        Some(core::Rect {
            origin: self.interaction.preview(id).unwrap_or(node.pos),
            size: node.size,
        })
    }

    pub fn viewport(&self) -> Viewport {
        self.interaction.viewport()
    }
    pub fn last_error(&self) -> Option<&FlowError> {
        self.last_error.as_ref()
    }
    fn stamp(&self) -> Stamp {
        Stamp {
            scene: self.interaction.editor.scene_shared(),
            nodes: self.interaction.editor.selected_nodes_shared(),
            edges: self.interaction.editor.selected_edges_shared(),
            viewport: self.viewport(),
            gesture: self.visible_gesture(),
            route_gesture: self.route_gesture(),
            error: self.last_error.clone(),
        }
    }
    fn route_gesture(&self) -> bool {
        matches!(
            &self.interaction.gesture,
            Some(Gesture::Move { .. } | Gesture::Connect { .. })
        )
    }

    fn clear_route_preview(&mut self) -> bool {
        self.route_revision.preview = self.route_revision.preview.wrapping_add(1);
        if self.preview_routes.is_empty() {
            return false;
        }
        self.preview_routes = core::EdgeRoutes::default();
        true
    }

    fn route_geometry_changed(&mut self, document: bool, cx: &mut Context<Self>) {
        if document {
            self.route_revision.document = self.route_revision.document.wrapping_add(1);
        }
        self.route_revision.preview = self.route_revision.preview.wrapping_add(1);
        if self.routed_picking {
            cx.emit(EdgeRouteGeometryChanged {
                revision: self.route_revision,
                preview: self.route_gesture()
                    || self.patch_preview.is_some()
                    || self.layout_preview.is_some(),
            });
        }
    }

    fn route_document_changed(&mut self, cx: &mut Context<Self>) {
        self.committed_routes
            .retain_matching(self.interaction.editor.graph());
        self.clear_route_preview();
        self.route_geometry_changed(true, cx);
    }
    fn visible_gesture(&self) -> Option<Gesture> {
        self.interaction
            .gesture
            .as_ref()
            .filter(|g| match g {
                Gesture::Pan { .. } => false,
                Gesture::Move { delta, .. } => *delta != WorldPoint::default(),
                Gesture::Box { start, end, .. } => start.distance(*end) > 3. / self.viewport().zoom,
                Gesture::Connect { .. } => true,
            })
            .cloned()
    }
    fn publish(&mut self, before: Stamp, cx: &mut Context<Self>) {
        use std::sync::Arc;
        let document = !Arc::ptr_eq(&before.scene, &self.interaction.editor.scene_shared());
        let selection = !Arc::ptr_eq(
            &before.nodes,
            &self.interaction.editor.selected_nodes_shared(),
        ) || !Arc::ptr_eq(
            &before.edges,
            &self.interaction.editor.selected_edges_shared(),
        );
        let viewport = before.viewport != self.viewport();
        let gesture = match (&before.gesture, &self.visible_gesture()) {
            (None, None) => false,
            (Some(a), Some(b)) => !a.same(b),
            _ => true,
        };
        let error = before.error != self.last_error;
        let route_gesture = self.route_gesture();
        self.camera.set(self.viewport());
        if document {
            self.cancel_stale_indexes();
            self.layout_preview = None;
            self.refresh_patch_preview();
            self.route_document_changed(cx);
            self.meshes
                .borrow_mut()
                .sync(self.interaction.editor.scene());
            cx.emit(FlowEvent::Changed);
        } else if before.route_gesture != route_gesture || (route_gesture && gesture) {
            if !route_gesture && self.clear_route_preview() {
                cx.notify();
            }
            self.route_geometry_changed(false, cx);
        }
        let source = self.selection_source;
        if selection {
            cx.emit(FlowEvent::SelectionChanged { source });
        }
        if viewport {
            cx.emit(FlowEvent::ViewportChanged(self.viewport()));
        }
        if error && let Some(error) = &self.last_error {
            cx.emit(FlowEvent::Error(error.clone()));
        }
        if let Some(model) = &self.model
            && (document || selection || error)
        {
            let editor = self.interaction.editor.clone();
            let _ = model.update(cx, |model, cx| {
                model.editor = editor;
                model.last_error = self.last_error.clone();
                if error && let Some(error) = &self.last_error {
                    cx.emit(FlowEvent::Error(error.clone()));
                }
                if document {
                    model.abort_layout();
                    cx.emit(FlowEvent::Changed);
                }
                if selection {
                    cx.emit(FlowEvent::SelectionChanged { source });
                }
                cx.notify();
            });
        }
        if document || selection || viewport {
            self.refresh_cards(cx);
        }
        if gesture || (viewport && self.visible_gesture().is_some()) {
            let scene = self.interaction.editor.scene_shared();
            let gesture = self.visible_gesture();
            let viewport = self.viewport();
            self.gesture_view.update(cx, |leaf, cx| {
                leaf.scene = scene;
                leaf.gesture = gesture;
                leaf.viewport = viewport;
                cx.notify();
            });
        }
        if document || selection || viewport || gesture || error {
            cx.notify();
        }
    }
    /// The opacity `node` is drawn at, `None` when not faded.
    fn dimmed(&self, node: core::NodeId) -> Option<f32> {
        self.emphasis
            .is_dimmed(node)
            .then(|| self.options.dimmed_node_opacity.clamp(0., 1.))
    }
    /// Fades nodes, such as all but a hovered signal path ([`core::NodeEmphasis`]). Only
    /// the cards whose fade changes render again; the document, scene, layout and history are
    /// untouched. Returns whether it changed.
    pub fn set_node_emphasis(
        &mut self,
        emphasis: core::NodeEmphasis,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.emphasis == emphasis {
            return false;
        }
        self.emphasis = emphasis;
        for (id, card) in &self.nodes {
            let dimmed = self.dimmed(*id);
            if card.read(cx).dimmed != dimmed {
                card.update(cx, |card, cx| {
                    card.dimmed = dimmed;
                    cx.notify();
                });
            }
        }
        if self.nodes.is_empty() {
            // Cards drawn inline (or none in view): the canvas draws them.
            cx.notify();
        }
        true
    }
    /// Draws `nodes` as ghosts: the cards and typed ports they would have once added, at
    /// their own `pos` and `size` in graph space, so they pan, zoom and clip with the canvas
    /// and sit above the graph. For drag ghosts, paste previews, palettes and templates; the
    /// host owns where they land and when they go. Ghosts are view state: the document,
    /// selection and history are untouched, their ids need not be free, and they are inert
    /// (no hit testing, focus or keyboard; see [`node_card`]). An empty list draws and costs
    /// nothing. Returns whether it changed.
    pub fn set_ghost_nodes(
        &mut self,
        nodes: impl IntoIterator<Item = Node>,
        cx: &mut Context<Self>,
    ) -> bool {
        let nodes: Vec<Node> = nodes.into_iter().collect();
        if nodes == self.ghosts {
            return false;
        }
        self.ghosts = nodes;
        cx.notify();
        true
    }
    /// The ghost nodes drawn ([`FlowViewport::set_ghost_nodes`]).
    pub fn ghost_nodes(&self) -> &[Node] {
        &self.ghosts
    }
    /// Which nodes are faded.
    pub fn node_emphasis(&self) -> &core::NodeEmphasis {
        &self.emphasis
    }
    /// Live tooltips for ports and edges: `tips` returns the readout for the hovered
    /// [`TipTarget`] (a [`guiraffe_components::LiveReadout`], converted), asked for when the
    /// tooltip opens. The readout follows its live value without rendering the canvas; one
    /// readout can serve every target (point its probe at the one asked for). A port the
    /// host has no readout for shows its static tooltip. `None` turns them off.
    pub fn set_live_tooltips(
        &mut self,
        tips: Option<
            impl Fn(&TipTarget, &mut App) -> Option<guiraffe_components::AnyReadout> + 'static,
        >,
        cx: &mut Context<Self>,
    ) {
        self.tips = tips.map(|tips| Rc::new(tips) as LiveTips);
        self.tip_edge = None;
        for card in self.nodes.values() {
            let tips = self.tips.clone();
            card.update(cx, |card, cx| {
                card.tips = tips;
                cx.notify();
            });
        }
        cx.notify();
    }
    /// Follow the pointer over edges for their tooltip zone. Renders only when the edge
    /// under the pointer changes or the pointer leaves the zone.
    fn track_tip_edge(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.tips.is_none() {
            return;
        }
        let hit = at
            .filter(|_| self.interaction.gesture.is_none())
            .and_then(|at| Some((self.document_edge_at(at)?, at)));
        let half = px(EDGE_TIP_ZONE / 2. - 1.);
        match (&mut self.tip_edge, hit) {
            (None, None) => {}
            (Some(old), Some((edge, at))) if old.edge == edge => {
                // The same edge: move the zone when the pointer leaves it, keep the readout.
                if (at.x - old.at.x).abs() >= half || (at.y - old.at.y).abs() >= half {
                    old.at = at;
                    cx.notify();
                }
            }
            (_, hit) => {
                // A new edge (or none): ask the host once, here, not on every render.
                self.tip_edge = hit.map(|(edge, at)| TipEdge {
                    edge,
                    at,
                    readout: self
                        .tips
                        .clone()
                        .and_then(|tips| tips(&TipTarget::Edge(edge), cx)),
                    scene: std::sync::Arc::as_ptr(&self.display_scene()) as usize,
                    viewport: self.viewport(),
                });
                cx.notify();
            }
        }
    }
    fn refresh_cards(&mut self, cx: &mut Context<Self>) {
        for (id, card) in &self.nodes {
            let Some(node) = self.interaction.editor.graph().nodes.get(id) else {
                continue;
            };
            let revision = self.interaction.editor.scene().node_revision(*id);
            let selected = self.interaction.editor.is_selected(*id);
            let zoom = self.viewport().zoom;
            let connected = node::connected_ports(self.interaction.editor.scene(), node);
            let dimmed = self.dimmed(*id);
            let old = card.read(cx);
            if old.revision != revision
                || old.node.selected != selected
                || old.zoom != zoom
                || old.connected != connected
                || old.dimmed != dimmed
            {
                card.update(cx, |card, cx| {
                    if card.revision != revision {
                        card.node = node.clone();
                        card.revision = revision;
                    }
                    card.connected = connected;
                    card.dimmed = dimmed;
                    card.node.selected = selected;
                    card.zoom = zoom;
                    cx.notify();
                });
            }
        }
    }
    /// Sets the selection to exactly these nodes and edges, by `source`; ids not in the
    /// graph are ignored. Returns whether it changed: the current selection again is a no-op
    /// and emits nothing. Positions, the viewport, keyboard focus, a gesture in progress and
    /// undo history are left as they are.
    pub fn set_selection(
        &mut self,
        nodes: impl IntoIterator<Item = core::NodeId>,
        edges: impl IntoIterator<Item = core::EdgeId>,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        let before = self.stamp();
        let changed = self.interaction.editor.set_selection(nodes, edges);
        self.selection_source = source;
        self.publish(before, cx);
        self.selection_source = Source::Pointer;
        changed
    }
    /// [`FlowViewport::set_selection`] from the model, which mirrors the change itself.
    pub(crate) fn adopt_selection(
        &mut self,
        nodes: &std::collections::BTreeSet<core::NodeId>,
        edges: &std::collections::BTreeSet<core::EdgeId>,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        if self
            .interaction
            .editor
            .set_selection(nodes.iter().copied(), edges.iter().copied())
        {
            self.refresh_cards(cx);
            cx.emit(FlowEvent::SelectionChanged { source });
            cx.notify();
        }
    }
    pub fn set_viewport(
        &mut self,
        viewport: Viewport,
        cx: &mut Context<Self>,
    ) -> Result<(), FlowError> {
        let before = self.stamp();
        self.interaction.set_viewport(viewport)?;
        self.camera_explicit.set(true);
        self.first_fit.set(false);
        self.publish(before, cx);
        Ok(())
    }
    pub fn edit(
        &mut self,
        operation: impl FnOnce(&mut Graph) -> Result<(), FlowError>,
        cx: &mut Context<Self>,
    ) -> Result<bool, FlowError> {
        let before = self.stamp();
        self.interaction.cancel();
        let changed = self.interaction.editor.edit(operation);
        self.publish(before, cx);
        changed
    }
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let before = self.stamp();
        self.interaction.cancel();
        let result = self.interaction.editor.undo();
        self.finish(result);
        self.publish(before, cx);
    }
    pub fn redo(&mut self, cx: &mut Context<Self>) {
        let before = self.stamp();
        self.interaction.cancel();
        let result = self.interaction.editor.redo();
        self.finish(result);
        self.publish(before, cx);
    }
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        let before = self.stamp();
        self.first_fit.set(false);
        self.interaction.fit(self.size());
        self.publish(before, cx);
    }
    fn size(&self) -> WorldPoint {
        let b = self.bounds.get();
        WorldPoint::new(b.size.width.as_f32(), b.size.height.as_f32())
    }
    fn pan_minimap(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let before = self.stamp();
        self.interaction.cancel();
        if let Some(bounds) = self.interaction.editor.scene().bounds() {
            let world = paint::minimap_world(self.local(position), self.size(), bounds);
            self.interaction
                .pan_to(self.size() * 0.5 - world * self.viewport().zoom);
            self.first_fit.set(false);
        }
        self.publish(before, cx);
    }
    /// One step of the canvas gesture (positions local to the canvas).
    fn canvas_step(&mut self, step: GestureStep<()>, window: &mut Window, cx: &mut Context<Self>) {
        let at = |p: Point<Pixels>| WorldPoint::new(p.x.as_f32(), p.y.as_f32());
        match step {
            GestureStep::Press(p) => {
                let was_animating = self.layout_preview.take().is_some();
                if let Some(model) = &self.model {
                    let _ = model.update(cx, |model, _| model.abort_layout());
                }
                if was_animating {
                    self.clear_route_preview();
                    self.route_geometry_changed(false, cx);
                    cx.notify();
                    return;
                }
                let before = self.stamp();
                self.focus.focus(window, cx);
                let m = p.modifiers;
                let edge = self
                    .routed_picking
                    .then(|| self.document_edge_at(p.position + self.bounds.get().origin));
                self.interaction.press_with_edge_hit(
                    at(p.position),
                    m.control || m.platform,
                    m.shift,
                    edge,
                );
                self.publish(before, cx);
            }
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                if self.interaction.gesture.is_some() {
                    let before = self.stamp();
                    self.interaction
                        .motion_with(at(d.position), d.modifiers.shift);
                    self.publish(before, cx);
                }
            }
            GestureStep::End(GestureDrag {
                position,
                modifiers,
                ..
            })
            | GestureStep::Click(Click {
                position,
                modifiers,
                ..
            }) => {
                let before = self.stamp();
                self.interaction.motion_with(at(position), modifiers.shift);
                let result = self.interaction.release(self.validator.as_deref());
                self.finish(result);
                self.publish(before, cx);
            }
            GestureStep::Cancel(_) => {
                let before = self.stamp();
                if !before.route_gesture && self.clear_route_preview() {
                    cx.notify();
                }
                self.interaction.cancel();
                self.publish(before, cx);
            }
            GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    /// One step of the minimap gesture: a press or a drag pans to the point under it.
    fn minimap_step(&mut self, step: GestureStep<()>, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.minimap.bounds().origin;
        match step {
            GestureStep::Press(p) => {
                self.focus.focus(window, cx);
                self.pan_minimap(origin + p.position, cx);
            }
            GestureStep::Begin(d) | GestureStep::Update(d) | GestureStep::End(d) => {
                self.pan_minimap(origin + d.position, cx)
            }
            GestureStep::Click(c) => self.pan_minimap(origin + c.position, cx),
            GestureStep::Cancel(_) | GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    fn local(&self, p: Point<Pixels>) -> WorldPoint {
        let origin = self.bounds.get().origin;
        WorldPoint::new((p.x - origin.x).as_f32(), (p.y - origin.y).as_f32())
    }
    fn finish(&mut self, result: Result<bool, FlowError>) {
        self.last_error = result.err();
    }
    fn zoom(&mut self, at: WorldPoint, factor: f32, cx: &mut Context<Self>) {
        let before = self.stamp();
        self.first_fit.set(false);
        self.interaction.zoom_at(at, factor);
        self.publish(before, cx);
    }
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let before = self.stamp();
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if mods.control || mods.platform {
            match key {
                "z" if mods.shift => self.redo(cx),
                "z" => self.undo(cx),
                "y" => self.redo(cx),
                "a" => {
                    let ids = self.graph().nodes.keys().copied().collect();
                    self.interaction.editor.select(&ids, false);
                    self.publish(before, cx);
                }
                _ => {}
            }
            return;
        }
        match key {
            "escape" => {
                if let Some(model) = &self.model {
                    let _ = model.update(cx, |model, _| model.abort_layout());
                }
                if self.layout_preview.take().is_some() {
                    self.route_geometry_changed(false, cx);
                    cx.notify();
                }
                if !before.route_gesture && self.clear_route_preview() {
                    cx.notify();
                }
                self.interaction.cancel();
                self.publish(before, cx);
            }
            "delete" | "backspace" => {
                self.interaction.cancel();
                let result = self.interaction.delete_selected();
                self.finish(result);
                self.publish(before, cx);
            }
            "+" | "=" => self.zoom(self.size() * 0.5, 1.2, cx),
            "-" => self.zoom(self.size() * 0.5, 1. / 1.2, cx),
            "f" => self.fit(cx),
            "left" | "right" | "up" | "down" => {
                self.interaction.cancel();
                let delta = match key {
                    "left" => WorldPoint::new(40., 0.),
                    "right" => WorldPoint::new(-40., 0.),
                    "up" => WorldPoint::new(0., 40.),
                    _ => WorldPoint::new(0., -40.),
                };
                self.interaction.pan_to(self.viewport().pan + delta);
                self.first_fit.set(false);
                self.publish(before, cx);
            }
            _ => {}
        }
    }
}
impl Focusable for FlowViewport {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl FlowViewport {
    /// The ghost cards in `area` (graph space), placed on screen by `viewport`.
    fn render_ghosts(
        &self,
        viewport: Viewport,
        area: core::Rect,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        if self.ghosts.is_empty() {
            return Vec::new();
        }
        let opacity = self.options.ghost_node_opacity.clamp(0., 1.);
        self.ghosts
            .iter()
            .filter(|node| {
                core::Rect::new(node.pos.x, node.pos.y, node.size.x, node.size.y).intersects(area)
            })
            .map(|node| {
                let at = viewport.screen(node.pos);
                div()
                    .absolute()
                    .left(px(at.x))
                    .top(px(at.y))
                    .w(px(node.size.x * viewport.zoom))
                    .h(px(node.size.y * viewport.zoom))
                    .when(opacity < 1., |ghost| ghost.opacity(opacity))
                    .child(node::node_card(
                        node,
                        viewport.zoom,
                        self.renderer.as_ref(),
                        window,
                        cx,
                    ))
                    .into_any_element()
            })
            .collect()
    }
}
impl Render for FlowViewport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let config = self.config.borrow_mut().take();
        if let Some(config) = config {
            self.first_fit
                .set(config.options.fit_on_init && !self.camera_explicit.get());
            let grid_changed = self.interaction.grid != config.options.snap_grid;
            self.interaction.grid = config.options.snap_grid;
            self.options = config.options;
            self.renderer = config.renderer;
            self.default_renderer = config.default_renderer;
            self.validator = config.validator;
            self.interaction.editor.policy = config.policy;
            if grid_changed && self.route_gesture() {
                self.route_geometry_changed(false, cx);
            }
        }
        let current = GuiraffeTheme::global(cx);
        if self
            .theme_cache
            .as_ref()
            .is_none_or(|cached| cached.as_ref() != current)
        {
            self.theme_cache = Some(Rc::new(current.clone()));
        }
        let theme = self
            .theme_cache
            .clone()
            .unwrap_or_else(|| Rc::new(current.clone()));
        let surfaces = theme.surfaces();
        let mut viewport = self.viewport();
        let size = if self.size() == WorldPoint::default() {
            WorldPoint::new(
                window.viewport_size().width.as_f32(),
                window.viewport_size().height.as_f32(),
            )
        } else {
            self.size()
        };
        if self.visible.edges.is_empty() {
            self.visible.edges = std::mem::take(&mut self.meshes.borrow_mut().edge_buffer);
        }
        let display = self.display_scene();
        let route_frame = routes::RouteFrame {
            scene: display.clone(),
            committed: self.committed_routes.clone(),
            preview: self.preview_routes.clone(),
            patch: self
                .patch_preview
                .as_ref()
                .filter(|_| self.layout_preview.is_none())
                .map(|(patch, _)| patch.clone()),
            gesture: self
                .interaction
                .gesture
                .as_ref()
                .filter(|gesture| matches!(gesture, Gesture::Move { .. }))
                .cloned(),
            grid: self.interaction.grid,
        };
        if self.first_fit.get() && display.has_deferred_edges() && !window.is_a11y_active() {
            viewport = self.interaction.fitted_viewport(size);
        }
        // Detail gets expensive when a fit would show thousands of tiny
        // cards and edges. Test density before collecting any visible IDs.
        let area = viewport.visible(size).expand(12. / viewport.zoom);
        let may_overview = self.interaction.gesture.is_none() && !window.is_a11y_active();
        let mut overview = may_overview
            && viewport.zoom <= 0.10
            && display.graph().nodes.len() >= 4_096
            && (viewport.zoom <= 0.05 || display.node_count_exceeds(area, 1_024));
        if !overview {
            display.visible_candidates(area, &mut self.visible);
            // Many cards too small to read: their full detail costs memory and mount time
            // in proportion to the graph and shows nothing. O(visible), like the cards.
            overview = may_overview
                && self.visible.nodes.len() > OVERVIEW_MIN_VISIBLE_NODES
                && cards_illegible(
                    display.graph(),
                    &self.visible.nodes,
                    viewport.zoom,
                    self.options.overview_card_height,
                );
        }
        if overview {
            self.visible.nodes.clear();
            self.visible.edges.clear();
        } else if !self.routed_picking {
            self.meshes.borrow_mut().refine_edge_candidates(
                &display,
                viewport,
                area,
                &mut self.visible.edges,
                None,
            );
        }
        if let Some(Gesture::Move { origins, .. }) = &self.interaction.gesture {
            self.visible.nodes.extend(origins.keys().copied());
            // From the scene drawn, so a previewed graph's hidden edges stay hidden.
            display.append_incident_edges(origins.keys().copied(), &mut self.visible.edges);
            self.visible.nodes.sort_unstable();
            self.visible.nodes.dedup();
            self.visible.edges.sort_unstable();
            self.visible.edges.dedup();
        }
        let replacements = if self.routed_picking && !overview {
            // Markers extend beyond the centerline near short terminal segments.
            let replacements = route_frame.visible_replacements(
                area.expand(16.),
                &mut self.visible.edges,
                self.route_scratch.get_mut(),
            );
            self.meshes.borrow_mut().refine_edge_candidates(
                &display,
                viewport,
                area,
                &mut self.visible.edges,
                Some(&replacements),
            );
            replacements
        } else {
            BTreeMap::new()
        };
        self.visible
            .nodes
            .retain(|id| self.interaction.editor.graph().nodes.contains_key(id));
        self.visible_counts = (self.visible.nodes.len(), self.visible.edges.len());
        self.counts.set(self.visible_counts);
        let inline_nodes =
            self.default_renderer && display.has_deferred_edges() && !window.is_a11y_active();
        if inline_nodes {
            self.nodes.clear();
        } else {
            self.nodes
                .retain(|id, _| self.visible.nodes.binary_search(id).is_ok());
        }
        let scene = self.interaction.editor.scene_shared();
        let selection = self.interaction.editor.selected_nodes_shared();
        if self.last_query_ids != self.visible.nodes
            || self
                .order_scene
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &scene))
            || self
                .order_selection
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &selection))
        {
            self.last_query_ids.clone_from(&self.visible.nodes);
            self.ordered_ids.clone_from(&self.visible.nodes);
            self.ordered_ids
                .sort_unstable_by_key(|id| self.interaction.editor.z_key(*id));
            self.order_scene = Some(scene);
            self.order_selection = Some(selection);
        }
        let mut nodes = Vec::with_capacity(self.visible.nodes.len());
        for id in &self.ordered_ids {
            let Some(node) = self.interaction.editor.graph().nodes.get(id) else {
                continue;
            };
            let revision = self.interaction.editor.scene().node_revision(*id);
            let selected = self.interaction.editor.is_selected(*id);
            let position = viewport.screen(self.interaction.preview(*id).unwrap_or_else(|| {
                display
                    .graph()
                    .nodes
                    .get(id)
                    .map_or(node.pos, |preview| preview.pos)
            }));
            let style = StyleRefinement::default()
                .absolute()
                .left(px(position.x))
                .top(px(position.y))
                .w(px(node.size.x * viewport.zoom))
                .h(px(node.size.y * viewport.zoom));
            if inline_nodes {
                let mut rendered = std::borrow::Cow::Borrowed(node);
                if node.selected != selected {
                    rendered.to_mut().selected = selected;
                }
                let connected = node::connected_ports(self.interaction.editor.scene(), &rendered);
                nodes.push(
                    node::render_card(
                        &rendered,
                        node::CardLook {
                            connected,
                            dimmed: self.dimmed(*id),
                            tips: self.tips.as_ref(),
                            inert: false,
                        },
                        viewport.zoom,
                        self.renderer.as_ref(),
                        Some(style),
                        window,
                        cx,
                    )
                    .into_any_element(),
                );
                continue;
            }
            let dimmed = self.dimmed(*id);
            let card = self.nodes.entry(*id).or_insert_with(|| {
                cx.new(|_| node::NodeCard {
                    node: {
                        let mut n = node.clone();
                        n.selected = selected;
                        n
                    },
                    connected: node::connected_ports(self.interaction.editor.scene(), node),
                    dimmed,
                    tips: self.tips.clone(),
                    revision,
                    #[cfg(test)]
                    renders: 0,
                    zoom: viewport.zoom,
                    renderer: self.renderer.clone(),
                })
            });
            // GPUI 0.3.7 does not replay accessibility nodes from its paint cache.
            if window.is_a11y_active() {
                let mut frame = div().child(card.clone());
                *frame.style() = style;
                nodes.push(frame.into_any_element());
            } else {
                nodes.push(card.clone().cached(style).into_any_element());
            }
        }
        let labels: Vec<_> = self
            .visible
            .edges
            .iter()
            .filter_map(|id| {
                let edge = if self.routed_picking {
                    display.graph().edges.get(id)?
                } else {
                    self.graph().edges.get(id)?
                };
                if edge.label.is_empty() || viewport.zoom < 0.4 {
                    return None;
                }
                let label = if let Some(path) = replacements.get(id) {
                    path.label
                } else {
                    let path = display.edge_route(*id)?;
                    let source = self.interaction.preview(edge.source.node);
                    let target = self.interaction.preview(edge.target.node);
                    if source.is_some() || target.is_some() {
                        core::EdgePath::new(self.graph(), edge, source, target)
                            .map_or(path.label, |p| p.label)
                    } else {
                        path.label
                    }
                };
                let p = viewport.screen(label);
                Some(
                    div()
                        .absolute()
                        .left(px(p.x))
                        .top(px(p.y - 10.))
                        .max_w(px(180.))
                        .overflow_hidden()
                        .rounded_md()
                        .bg(surfaces.surface.to_hsla())
                        .text_color(surfaces.dimmed.to_hsla())
                        .text_size(px(Size::Xs.font_size() * theme.scale))
                        .px_1()
                        .child(edge.label.clone()),
                )
            })
            .collect();
        let ghosts = self.render_ghosts(viewport, area, window, cx);
        let bounds = self.bounds.clone();
        let weak = cx.entity().downgrade();
        let first_fit = self.first_fit.clone();
        let scene = self.interaction.editor.scene_shared();
        let graph_nonempty = scene.bounds().is_some();
        let prepare_indexes = scene.index_pending()
            && self
                .index_job
                .as_ref()
                .is_none_or(|(active, _)| !std::sync::Arc::ptr_eq(active, &scene));
        let meshes = self.meshes.clone();
        // Animated edges: phase from the app clock; none at all under reduced motion.
        let now = cx.background_executor().now();
        let epoch = *self.anim_epoch.get_or_insert(now);
        let phase = (!cx.reduce_motion())
            .then(|| (now.saturating_duration_since(epoch).as_millis() % 1000) as f32 / 1000.);
        // What anchors follow from, recorded as the canvas paints (see `AnchorFrame`).
        let anchor_scene = std::sync::Arc::as_ptr(&display) as usize;
        let anchor_drag = match &self.interaction.gesture {
            Some(Gesture::Move {
                origins,
                axes,
                delta,
                dominant,
                ..
            }) => Some((
                std::sync::Arc::as_ptr(origins) as usize,
                std::sync::Arc::as_ptr(axes) as usize,
                *delta,
                *dominant,
                self.interaction.grid,
            )),
            _ => None,
        };
        let anchors = self.anchors.clone();
        let anchors_owner = cx.entity().downgrade();
        let painted_routes = self.painted_routes.clone();
        let revision = self.route_revision;
        let minimap = self.options.minimap;
        let mut frame = paint::Frame::new(
            &self.interaction,
            &mut self.visible,
            self.options.background,
            self.options.minimap,
            &theme,
            phase,
        )
        .with_grid_style(self.options.grid);
        frame.overview = overview;
        frame.replacements = replacements;
        let frame = Rc::new(RefCell::new(
            frame.with_scene(display).with_viewport(viewport),
        ));
        let base_frame = frame.clone();
        let map_meshes = self.meshes.clone();
        // The hovered edge's tooltip zone: asked for when the edge under the pointer changes.
        // Dropped when its edge is gone or the scene or camera changed under the pointer.
        let display_ptr = std::sync::Arc::as_ptr(&self.display_scene()) as usize;
        if self.tip_edge.as_ref().is_some_and(|tip| {
            tip.scene != display_ptr
                || tip.viewport != self.viewport()
                || !self.graph().edges.contains_key(&tip.edge)
        }) {
            self.tip_edge = None;
        }
        let edge_tip = self
            .tip_edge
            .as_ref()
            .filter(|_| self.tips.is_some())
            .and_then(|tip| {
                let (readout, at) = (tip.readout.as_ref()?, tip.at);
                let origin = self.bounds.get().origin;
                let side = px(EDGE_TIP_ZONE);
                let corner = point(at.x - origin.x - side / 2., at.y - origin.y - side / 2.);
                Some(guiraffe_components::readout_zone(
                    "flow-edge-tip",
                    Bounds::new(corner, guiraffe_gpui::size(side, side)),
                    readout,
                ))
            });
        let mut root = div()
            .id("flow")
            .test_support()
            // The canvas is an editor surface (keys act on the selection), so it does take
            // focus on click, like a text input (API conventions §12.3).
            .role(guiraffe_gpui::Role::Canvas)
            .aria_label("Flow diagram")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(surfaces.body.to_hsla())
            .gestures(&self.gestures)
            // Edge tooltips follow the pointer only when the host gives live tooltips.
            .when(self.tips.is_some(), |root| {
                root.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.track_tip_edge(Some(event.position), cx)
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered {
                        this.track_tip_edge(None, cx);
                    }
                }))
            })
            .child(
                canvas(
                    move |b, _, cx| {
                        let changed = bounds.get() != b;
                        bounds.set(b);
                        if prepare_indexes {
                            let index_leaf = weak.clone();
                            cx.defer(move |cx| {
                                let _ = index_leaf.update(cx, |leaf, cx| leaf.prepare_indexes(cx));
                            });
                        }
                        if first_fit.get()
                            && graph_nonempty
                            && b.size.width > px(80.)
                            && b.size.height > px(80.)
                        {
                            first_fit.set(false);
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |this, cx| this.fit(cx));
                            });
                        } else if changed {
                            cx.defer(move |cx| cx.notify(weak.entity_id()));
                        }
                    },
                    move |b, _, window, cx| {
                        painted_routes.replace(Some(routes::PaintedRoutes {
                            frame: route_frame.clone(),
                            bounds: b,
                            clip: b.intersect(&window.content_mask().bounds),
                            viewport,
                            revision,
                            window: window.window_handle(),
                            overview,
                            minimap,
                        }));
                        let painted = AnchorFrame {
                            bounds: b,
                            viewport,
                            scene: anchor_scene,
                            drag: anchor_drag,
                        };
                        // At most once per frame, and only when something anchors follow
                        // from changed; an unchanged repaint compares and allocates nothing.
                        if anchors.get() != Some(painted) {
                            anchors.set(Some(painted));
                            let owner = anchors_owner.clone();
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |_, cx| cx.emit(AnchorsMoved));
                            });
                        }
                        base_frame
                            .borrow_mut()
                            .paint(b, &mut meshes.borrow_mut(), window)
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(self.gesture_view.clone())
            .children(edge_tip)
            .children(labels)
            .children(nodes)
            .children(ghosts)
            .when(self.options.minimap, |root| {
                let map = paint::minimap_rect(self.size());
                root.child(
                    div()
                        .id("flow-minimap")
                        .test_support()
                        .absolute()
                        .left(px(map.origin.x))
                        .top(px(map.origin.y))
                        .w(px(map.size.x))
                        .h(px(map.size.y))
                        .bg(surfaces.surface.to_hsla())
                        .border_1()
                        .border_color(surfaces.border.to_hsla())
                        .rounded_md()
                        .shadow_md()
                        .occlude()
                        .gestures(&self.minimap),
                )
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| {
                            frame
                                .borrow()
                                .paint_minimap(b, &mut map_meshes.borrow_mut(), window);
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control || event.modifiers.platform {
                    this.zoom(
                        this.local(event.position),
                        (delta.y.as_f32() * 0.008).clamp(-80., 80.).exp(),
                        cx,
                    );
                } else {
                    let before = this.stamp();
                    this.interaction.cancel();
                    this.interaction.pan_to(
                        this.viewport().pan + WorldPoint::new(delta.x.as_f32(), delta.y.as_f32()),
                    );
                    this.first_fit.set(false);
                    this.publish(before, cx);
                }
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom(this.local(event.position), 1. + event.delta, cx)
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.selection_source = Source::Keyboard;
                this.key(event, cx);
                this.selection_source = Source::Pointer;
            }));
        if self.options.controls {
            root = root.child(self.controls(cx));
        }
        if self.options.toolbar
            && let Some(node) = self
                .interaction
                .editor
                .selected_nodes()
                .iter()
                .next()
                .and_then(|id| self.graph().nodes.get(id))
        {
            let p = viewport.screen(self.interaction.preview(node.id).unwrap_or(node.pos));
            root = root.child(
                div()
                    .absolute()
                    .left(px(p.x))
                    .top(px(p.y - 34.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        guiraffe_components::button::Button::new("flow-delete")
                            .with_size(guiraffe_components::kit::Size::Medium)
                            .label("Delete selected")
                            .tab_stop(guiraffe_core::tab_stop(None))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let before = this.stamp();
                                let result = this.interaction.delete_selected();
                                this.finish(result);
                                this.publish(before, cx);
                            })),
                    ),
            );
        }
        if let Some(error) = &self.last_error {
            root = root.child(
                div()
                    .absolute()
                    .left_2()
                    .bottom_2()
                    // Scheme-aware error color, not a fixed shade.
                    .text_color(
                        guiraffe_core::GuiraffeTheme::global(cx)
                            .variant(Some(ColorName::Red), guiraffe_core::Variant::Light)
                            .foreground
                            .to_hsla(),
                    )
                    .child(error.to_string()),
            );
        }
        root
    }
}
impl FlowViewport {
    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use guiraffe_components::button::Button;
        div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top_2()
            .left_2()
            .flex()
            .gap_1()
            .child(
                Button::new("flow-zoom-in")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .tab_stop(guiraffe_core::tab_stop(None))
                    .accessibility_label("Zoom in")
                    .label("+")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(this.size() * 0.5, 1.2, cx))),
            )
            .child(
                Button::new("flow-zoom-out")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .tab_stop(guiraffe_core::tab_stop(None))
                    .accessibility_label("Zoom out")
                    .label("−")
                    .on_click(
                        cx.listener(|this, _, _, cx| this.zoom(this.size() * 0.5, 1. / 1.2, cx)),
                    ),
            )
            .child(
                Button::new("flow-fit")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .tab_stop(guiraffe_core::tab_stop(None))
                    .accessibility_label("Fit to view")
                    .label("Fit")
                    .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
            )
            .child(
                Button::new("flow-undo")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .tab_stop(guiraffe_core::tab_stop(None))
                    .label("Undo")
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(
                Button::new("flow-redo")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .tab_stop(guiraffe_core::tab_stop(None))
                    .label("Redo")
                    .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
            )
    }
}

use guiraffe_core::widget_spec;
mod widget_specs;

/// Register the retained node graph for document authoring.
pub fn init(cx: &mut App) {
    if !cx.has_global::<GuiraffeTheme>() {
        guiraffe_components::kit::init(cx);
    }
    state::document::register(cx);
}
