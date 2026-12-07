use crate::{Gesture, WorldPoint, core, paint};
use core::{Edge, EdgeId, EdgePath, EdgeRoutes, NodeId, Rect, Scene, Viewport};
use gpui_kit::{Bounds, Pixels, Point};
use std::{collections::BTreeMap, sync::Arc};

/// The winning edge and its nearest visible centerline point in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeHit {
    pub edge: EdgeId,
    pub point: WorldPoint,
}

#[derive(Clone)]
pub(crate) struct RouteFrame {
    pub scene: Arc<Scene>,
    pub committed: EdgeRoutes,
    pub gesture: Option<Gesture>,
    pub grid: Option<f32>,
}

#[derive(Default)]
pub(crate) struct RouteScratch {
    candidates: Vec<EdgeId>,
    extra: Vec<EdgeId>,
}

impl RouteFrame {
    fn position(&self, id: NodeId) -> Option<WorldPoint> {
        self.gesture
            .as_ref()?
            .preview(id, self.scene.graph(), self.grid)
    }

    fn replacement(&self, edge: &Edge) -> Option<Arc<EdgePath>> {
        let graph = self.scene.graph();
        let position = |id| self.position(id);
        if let Some(path) = self.committed.path(graph, edge, position) {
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
        self.committed.query(area, extra);
        candidates.extend_from_slice(extra);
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
        self.append_overrides(area, candidates, &mut scratch.extra);
        candidates.sort_unstable();
        candidates.dedup();
        let mut replacements = BTreeMap::new();
        candidates.retain(|id| {
            let Some(edge) = self.scene.graph().edges.get(id) else {
                return false;
            };
            let Some(path) = self.replacement(edge) else {
                // A custom candidate whose binding no longer matches is only
                // visible if its built-in route is visible.
                return scratch.extra.binary_search(id).is_err()
                    || self
                        .scene
                        .edge_route(*id)
                        .is_some_and(|p| p.bounds.intersects(area));
            };
            if !path.bounds.intersects(area) {
                return false;
            }
            replacements.insert(*id, path);
            true
        });
        replacements
    }

    fn hit(
        &self,
        world: WorldPoint,
        clip: Rect,
        zoom: f32,
        scratch: &mut RouteScratch,
    ) -> Option<EdgeHit> {
        let graph = self.scene.graph();
        let tolerance = 6. / zoom;
        let port_radius = (9. / zoom).max(crate::HANDLE_RADIUS);
        let cursor = Rect::between(world, world);
        self.scene
            .query_nodes(cursor.expand(port_radius), &mut scratch.extra);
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
                        .any(|handle| handle.position(rect).distance(world) <= port_radius)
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
        scratch.candidates.iter().rev().find_map(|id| {
            let edge = graph.edges.get(id)?;
            let path = self
                .replacement(edge)
                .or_else(|| self.scene.edge_route(*id))?;
            if !path.bounds.intersects(area) {
                return None;
            }
            let (point, distance) = path.nearest_point(world, clip)?;
            (distance <= tolerance).then_some(EdgeHit { edge: *id, point })
        })
    }
}

pub(crate) struct PaintedRoutes {
    pub frame: RouteFrame,
    pub bounds: Bounds<Pixels>,
    pub clip: Bounds<Pixels>,
    pub viewport: Viewport,
    pub overview: bool,
    pub minimap: bool,
}

impl PaintedRoutes {
    pub fn hit(&self, at: Point<Pixels>, scratch: &mut RouteScratch) -> Option<EdgeHit> {
        if self.overview || !self.clip.contains(&at) {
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
        self.frame.hit(
            self.viewport.world(local(at)),
            clip,
            self.viewport.zoom,
            scratch,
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
                frame.hit(point, area, 1., &mut scratch),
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
        assert_eq!(frame.hit(point, area, 1., &mut scratch), None);
    }
}
