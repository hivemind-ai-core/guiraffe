use crate::{Gesture, WorldPoint, core, paint};
use core::{
    Edge, EdgeId, EdgePath, EdgePolyline, EdgeRoutes, Endpoint, GraphPatch, NodeId, Rect, Scene,
    Viewport,
};
use guiraffe_gpui::{AnyWindowHandle, Bounds, EntityId, Pixels, Point};
use std::{collections::BTreeMap, sync::Arc};

/// The winning edge and the nearest centerline point of its visible stroke in world space.
/// A wide stroke can put this point outside the canvas clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeHit {
    pub edge: EdgeId,
    pub point: WorldPoint,
}

/// One resolved centerline and the context of the canvas paint used to pick it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PaintedEdgeCenterline {
    /// The same identity and nearest point returned by the lightweight pick.
    pub hit: EdgeHit,
    /// Index of the first vertex of the winning segment in `points()`.
    pub segment: usize,
    /// Fraction along that segment from its first vertex to its second.
    pub fraction: f32,
    /// Whether this edge was added or replaced by the displayed graph patch.
    pub preview_only: bool,
    /// Canvas bounds in window logical pixels.
    pub bounds: Bounds<Pixels>,
    /// Canvas bounds intersected with the paint content mask, in window logical pixels.
    pub clip: Bounds<Pixels>,
    /// Maps world coordinates to logical pixels relative to `bounds.origin`.
    pub viewport: Viewport,
    /// Route input revision captured for the paint. Several paints can share a
    /// revision, including camera changes and newly published host routes.
    pub revision: EdgeRouteRevision,
    window: AnyWindowHandle,
    minimap: bool,
    endpoints: [Endpoint; 2],
    path: Arc<EdgePath>,
}

impl PaintedEdgeCenterline {
    /// Full world-space centerline samples, in source-to-target order.
    /// Use the viewport and clip to constrain overlays drawn from these samples.
    pub fn points(&self) -> &[WorldPoint] {
        &self.path.points
    }
}

/// Identity of the document and preview geometry used by a host routing job.
/// Camera changes leave this revision alone unless they end an active gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeRouteRevision {
    pub(crate) canvas: EntityId,
    pub(crate) document: u64,
    pub(crate) preview: u64,
}

/// One atomic update of the mounted canvas's host geometry.
pub enum EdgeRouteUpdate<'a> {
    /// Apply changes against the document. An absent path restores built-in
    /// routing. Clear the route preview in the same update when committing a drag.
    Committed {
        changes: &'a [(EdgeId, Option<EdgePolyline>)],
        clear_preview: bool,
    },
    /// Apply sparse changes against the displayed graph at its preview positions.
    /// An absent path removes this layer's override for that edge.
    Preview(&'a [(EdgeId, Option<EdgePolyline>)]),
    /// End the preview and invalidate results still in flight.
    ClearPreview,
}

/// Emitted by the viewport when the world geometry a host routes from changes.
/// Subscribe after enabling host routing, and coalesce updates for background work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeRouteGeometryChanged {
    pub revision: EdgeRouteRevision,
    /// The displayed inputs are a patch, layout or pointer preview.
    pub preview: bool,
}

#[derive(Clone)]
pub(crate) struct RouteFrame {
    pub scene: Arc<Scene>,
    pub committed: EdgeRoutes,
    pub preview: EdgeRoutes,
    pub patch: Option<Arc<GraphPatch>>,
    pub gesture: Option<Gesture>,
    pub grid: Option<f32>,
}

#[derive(Default)]
pub(crate) struct RouteScratch {
    candidates: Vec<EdgeId>,
    extra: Vec<EdgeId>,
}

impl RouteFrame {
    fn preview_only(&self, id: EdgeId) -> bool {
        self.patch
            .as_ref()
            .is_some_and(|patch| patch.added.iter().any(|edge| edge.id == id))
    }

    fn position(&self, id: NodeId) -> Option<WorldPoint> {
        self.gesture
            .as_ref()?
            .preview(id, self.scene.graph(), self.grid)
    }

    fn replacement(&self, edge: &Edge) -> Option<Arc<EdgePath>> {
        let graph = self.scene.graph();
        let position = |id| self.position(id);
        if let Some(path) = self.preview.path(graph, edge, position) {
            return Some(path.clone());
        }
        if self
            .patch
            .as_ref()
            .is_none_or(|patch| !patch.hidden.contains(&edge.id))
            && let Some(path) = self.committed.path(graph, edge, position)
        {
            return Some(path.clone());
        }
        let from = position(edge.source.node);
        let to = position(edge.target.node);
        if from.is_some() || to.is_some() {
            return EdgePath::new(graph, edge, from, to).ok().map(Arc::new);
        }
        None
    }

    fn append_overrides(&self, area: Rect, candidates: &mut Vec<EdgeId>, extra: &mut Vec<EdgeId>) {
        let graph = self.scene.graph();
        for (layer, patch) in [
            (&self.committed, self.patch.as_deref()),
            (&self.preview, None),
        ] {
            if layer.is_empty() {
                continue;
            }
            layer.query(area, extra);
            candidates.extend(extra.iter().copied().filter(|id| {
                graph.edges.get(id).is_some_and(|edge| {
                    patch.is_none_or(|patch| !patch.hidden.contains(id))
                        && layer
                            .path(graph, edge, |node| self.position(node))
                            .is_some()
                })
            }));
        }
    }

    fn append_moving_edges(&self, candidates: &mut Vec<EdgeId>) {
        if let Some(Gesture::Move { origins, .. }) = &self.gesture {
            self.scene
                .append_incident_edges(origins.keys().copied(), candidates);
        }
    }

    /// Keep a single route per changed visible edge for paint, labels and markers.
    pub fn visible_replacements(
        &self,
        area: Rect,
        candidates: &mut Vec<EdgeId>,
        scratch: &mut RouteScratch,
    ) -> BTreeMap<EdgeId, Arc<EdgePath>> {
        if self.committed.is_empty() && self.preview.is_empty() && self.gesture.is_none() {
            return BTreeMap::new();
        }
        let count = candidates.len();
        self.append_overrides(area, candidates, &mut scratch.extra);
        if candidates.len() != count {
            candidates.sort_unstable();
            candidates.dedup();
        }
        let mut replacements = BTreeMap::new();
        candidates.retain(|id| {
            let Some(edge) = self.scene.graph().edges.get(id) else {
                return false;
            };
            let Some(path) = self.replacement(edge) else {
                return true;
            };
            if !edge.stroke_bounds(path.bounds).intersects(area) {
                return false;
            }
            replacements.insert(*id, path);
            true
        });
        replacements
    }

    fn pick<L, T>(
        &self,
        world: WorldPoint,
        clip: Rect,
        zoom: f32,
        scratch: &mut RouteScratch,
        locate: impl Fn(usize, f32) -> L,
        project: impl FnOnce(EdgeHit, &Edge, Arc<EdgePath>, L) -> T,
    ) -> Option<T> {
        let graph = self.scene.graph();
        let tolerance = 6. / zoom;
        let port_radius = (9. / zoom).max(crate::HANDLE_RADIUS);
        let cursor = Rect::between(world, world);
        self.scene.query_nodes(
            cursor.expand(guiraffe_flow_core::MarkerShape::largest_extent(port_radius)),
            &mut scratch.extra,
        );
        if let Some(Gesture::Move { origins, .. }) = &self.gesture {
            scratch.extra.extend(origins.keys().copied());
        }
        if scratch.extra.iter().any(|id| {
            graph.nodes.get(id).is_some_and(|node| {
                let rect = Rect {
                    origin: self.position(*id).unwrap_or(node.pos),
                    size: node.size,
                };
                rect.contains(world)
                    || node
                        .handles
                        .iter()
                        .any(|handle| handle.hit(rect, port_radius, world))
            })
        }) {
            return None;
        }
        let area = cursor.expand(tolerance);
        self.scene
            .query_edge_candidates(area, &mut scratch.candidates);
        self.append_overrides(area, &mut scratch.candidates, &mut scratch.extra);
        self.append_moving_edges(&mut scratch.candidates);
        scratch.candidates.sort_unstable();
        scratch.candidates.dedup();
        let (hit, edge, path, location) = scratch.candidates.iter().rev().find_map(|id| {
            let edge = graph.edges.get(id)?;
            let path = self
                .replacement(edge)
                .or_else(|| self.scene.edge_route(*id))?;
            if !edge.stroke_bounds(path.bounds).intersects(area) {
                return None;
            }
            let radius = edge.stroke_pick_radius(tolerance);
            // A wide stroke can be visible even when its centerline is clipped.
            let half_width = edge.stroke_pick_radius(0.);
            let pick_clip = if half_width > 0. {
                clip.expand(half_width)
            } else {
                clip
            };
            let (point, distance, location) = path.nearest_point_by(world, pick_clip, &locate)?;
            (distance <= radius).then_some((EdgeHit { edge: *id, point }, edge, path, location))
        })?;
        Some(project(hit, edge, path, location))
    }
}

pub(crate) struct PaintedRoutes {
    pub frame: RouteFrame,
    pub bounds: Bounds<Pixels>,
    pub clip: Bounds<Pixels>,
    pub viewport: Viewport,
    pub revision: EdgeRouteRevision,
    pub window: AnyWindowHandle,
    pub overview: bool,
    pub minimap: bool,
}

impl PaintedRoutes {
    pub fn hit(&self, at: Point<Pixels>, scratch: &mut RouteScratch) -> Option<EdgeHit> {
        self.pick(at, scratch, |_, _| (), |hit, _, _, ()| hit)
    }

    pub fn centerline(
        &self,
        at: Point<Pixels>,
        scratch: &mut RouteScratch,
    ) -> Option<PaintedEdgeCenterline> {
        self.pick(
            at,
            scratch,
            |segment, fraction| (segment, fraction),
            |hit, edge, path, (segment, fraction)| PaintedEdgeCenterline {
                hit,
                segment,
                fraction,
                preview_only: self.frame.preview_only(hit.edge),
                bounds: self.bounds,
                clip: self.clip,
                viewport: self.viewport,
                revision: self.revision,
                window: self.window,
                minimap: self.minimap,
                endpoints: [edge.source.clone(), edge.target.clone()],
                path,
            },
        )
    }

    pub fn centerline_is_current(&self, sample: &PaintedEdgeCenterline) -> bool {
        if self.overview
            || self.window.window_id() != sample.window.window_id()
            || self.revision.canvas != sample.revision.canvas
            || self.bounds != sample.bounds
            || self.clip != sample.clip
            || self.viewport != sample.viewport
            || self.minimap != sample.minimap
        {
            return false;
        }
        let id = sample.hit.edge;
        let Some(edge) = self.frame.scene.graph().edges.get(&id) else {
            return false;
        };
        edge.source == sample.endpoints[0]
            && edge.target == sample.endpoints[1]
            && self.frame.preview_only(id) == sample.preview_only
            && self
                .frame
                .replacement(edge)
                .or_else(|| self.frame.scene.edge_route(id))
                .is_some_and(|path| {
                    Arc::ptr_eq(&path, &sample.path) || path.points == sample.path.points
                })
    }

    fn pick<L, T>(
        &self,
        at: Point<Pixels>,
        scratch: &mut RouteScratch,
        locate: impl Fn(usize, f32) -> L,
        project: impl FnOnce(EdgeHit, &Edge, Arc<EdgePath>, L) -> T,
    ) -> Option<T> {
        if self.overview
            || self.clip.size.width <= guiraffe_gpui::px(0.)
            || self.clip.size.height <= guiraffe_gpui::px(0.)
            || !self.clip.contains(&at)
        {
            return None;
        }
        let local = |p: Point<Pixels>| {
            WorldPoint::new(
                (p.x - self.bounds.origin.x).as_f32(),
                (p.y - self.bounds.origin.y).as_f32(),
            )
        };
        let size = WorldPoint::new(
            self.bounds.size.width.as_f32(),
            self.bounds.size.height.as_f32(),
        );
        if self.minimap && paint::minimap_rect(size).contains(local(at)) {
            return None;
        }
        let clip = Rect::between(
            self.viewport.world(local(self.clip.origin)),
            self.viewport.world(local(self.clip.bottom_right())),
        );
        self.frame.pick(
            self.viewport.world(local(at)),
            clip,
            self.viewport.zoom,
            scratch,
            locate,
            project,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{EdgePolyline, Graph, LayoutCancellation, Node};

    #[test]
    fn host_gutter_is_indexed_even_before_deferred_base_indexes() {
        let graph = Graph::from_parts(
            [
                Node::new(1, "", WorldPoint::new(0., 0.)),
                Node::new(2, "", WorldPoint::new(2000., 0.)),
            ],
            [Edge::new(9, 1, 2)],
        )
        .expect("graph");
        let scene = Arc::new(Scene::new_deferred(graph).expect("deferred scene"));
        let edge = &scene.graph().edges[&9];
        let path = crate::tests::gutter_route(scene.graph(), edge, 600.);
        let mut committed = EdgeRoutes::default();
        committed
            .apply(scene.graph(), &[(9, Some(path))], |_| None)
            .expect("set");
        let frame = RouteFrame {
            scene: scene.clone(),
            committed,
            preview: EdgeRoutes::default(),
            patch: None,
            gesture: None,
            grid: None,
        };
        let area = Rect::new(950., 550., 100., 100.);
        let point = WorldPoint::new(1000., 600.);
        let mut scratch = RouteScratch::default();
        let mut ids = Vec::new();
        for prepare in [false, true] {
            if prepare {
                assert!(
                    scene
                        .prepare_indexes(&LayoutCancellation::default())
                        .expect("index")
                );
            }
            scene.query_edge_candidates(area, &mut ids);
            assert!(ids.is_empty());
            assert_eq!(
                frame
                    .visible_replacements(area, &mut ids, &mut scratch)
                    .len(),
                1
            );
            assert_eq!(ids, [9]);
            assert_eq!(
                frame.pick(
                    point,
                    area,
                    1.,
                    &mut scratch,
                    |_, _| (),
                    |hit, _, _, ()| hit
                ),
                Some(EdgeHit { edge: 9, point })
            );
        }
        let other = EdgePolyline::new(vec![
            WorldPoint::new(160., 36.),
            WorldPoint::new(2000., 36.),
        ])
        .expect("line");
        let mut frame = frame;
        frame
            .committed
            .apply(scene.graph(), &[(9, Some(other))], |_| None)
            .expect("move");
        assert_eq!(
            frame.pick(
                point,
                area,
                1.,
                &mut scratch,
                |_, _| (),
                |hit, _, _, ()| hit
            ),
            None
        );
    }
}
