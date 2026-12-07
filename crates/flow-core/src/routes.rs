//! Host geometry and its sparse spatial index, independent of document history.
use crate::{
    Edge, EdgeId, EdgePath, Endpoint, FlowError, Graph, NodeId, Point, Rect, Side, SpatialIndex,
};
use std::{collections::BTreeMap, sync::Arc};

/// Validated world-space samples, ordered from the source port to the target port.
/// Supply intermediate samples for rounded corners. The first and last points
/// should coincide with the active port anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgePolyline(Arc<EdgePath>);

impl EdgePolyline {
    pub fn new(mut points: Vec<Point>) -> Result<Self, FlowError> {
        // Leave headroom for stroke tessellation and viewport projection.
        let limit = f32::MAX.sqrt() / 16.;
        if points
            .iter()
            .any(|p| p.x.abs() > limit || p.y.abs() > limit || !p.finite())
        {
            return Err(FlowError::InvalidGeometry);
        }
        points.dedup();
        if points.len() < 2 {
            return Err(FlowError::InvalidGeometry);
        }
        let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        if !length.is_finite() || length <= 0. {
            return Err(FlowError::InvalidGeometry);
        }
        let mut remaining = length * 0.5;
        let mut label = points[0];
        let mut bounds = Rect::between(label, label);
        for pair in points.windows(2) {
            let distance = pair[0].distance(pair[1]);
            if remaining >= 0. && remaining <= distance && distance > 0. {
                label = pair[0] + (pair[1] - pair[0]) * (remaining / distance);
                remaining = -1.;
            } else if remaining >= 0. {
                remaining -= distance;
            }
            bounds = bounds.union(Rect::between(pair[0], pair[1]));
        }
        Ok(Self(Arc::new(EdgePath {
            points,
            label,
            bounds: bounds.expand(2.),
        })))
    }
}

/// A sparse map of host paths and their bounds. Clones share unchanged paths
/// and index branches. Edges remain owned by the graph.
#[derive(Clone, Debug, Default)]
pub struct EdgeRoutes {
    entries: imbl::OrdMap<EdgeId, BoundRoute>,
    index: SpatialIndex,
}

type PortGeometry = (Point, Side);

#[derive(Clone, Debug, PartialEq)]
struct BoundRoute {
    source: Endpoint,
    target: Endpoint,
    anchors: (PortGeometry, PortGeometry),
    path: EdgePolyline,
    bounds: Rect,
}

impl BoundRoute {
    fn anchors(
        graph: &Graph,
        edge: &Edge,
        position: impl Fn(NodeId) -> Option<Point>,
    ) -> Result<(PortGeometry, PortGeometry), FlowError> {
        let anchor = |endpoint: &Endpoint| {
            let (node, handle) = graph.handle(endpoint)?;
            let rect = Rect {
                origin: position(node.id).unwrap_or(node.pos),
                size: node.size,
            };
            Ok((handle.position(rect), handle.side))
        };
        Ok((anchor(&edge.source)?, anchor(&edge.target)?))
    }

    fn matches(
        &self,
        graph: &Graph,
        edge: &Edge,
        position: impl Fn(NodeId) -> Option<Point>,
    ) -> bool {
        self.source == edge.source
            && self.target == edge.target
            && Self::anchors(graph, edge, position).is_ok_and(|anchors| anchors == self.anchors)
    }
}

impl EdgeRoutes {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Apply a batch atomically. A path replaces the current entry and `None`
    /// resets it. Repeated IDs take the last value. Unknown Set IDs fail the
    /// entire batch, while resetting an absent ID is a no-op.
    pub fn apply(
        &mut self,
        graph: &Graph,
        changes: &[(EdgeId, Option<EdgePolyline>)],
        position: impl Fn(NodeId) -> Option<Point>,
    ) -> Result<bool, FlowError> {
        let mut staged = BTreeMap::new();
        for (id, path) in changes {
            let entry = if let Some(path) = path {
                let edge = graph
                    .edges
                    .get(id)
                    .ok_or_else(|| FlowError::Rejected(format!("No edge with ID {id}")))?;
                Some(BoundRoute {
                    source: edge.source.clone(),
                    target: edge.target.clone(),
                    anchors: BoundRoute::anchors(graph, edge, &position)?,
                    path: path.clone(),
                    bounds: edge.stroke_bounds(path.0.bounds),
                })
            } else {
                None
            };
            staged.insert(*id, entry);
        }
        let mut bounds = BTreeMap::new();
        for (id, entry) in staged {
            if self.entries.get(&id) == entry.as_ref() {
                continue;
            }
            if let Some(entry) = entry {
                bounds.insert(id, Some(entry.bounds));
                self.entries.insert(id, entry);
            } else {
                bounds.insert(id, None);
                self.entries.remove(&id);
            }
        }
        if bounds.is_empty() {
            return Ok(false);
        }
        if self.entries.is_empty() {
            self.index = SpatialIndex::default();
        } else {
            self.index.update(&bounds);
        }
        Ok(true)
    }

    /// Discard routes whose edge or endpoint geometry changed in a document edit.
    pub fn retain_matching(&mut self, graph: &Graph) {
        self.retain_matching_at(graph, |_| None);
    }

    /// Discard routes that have no matching edge at the effective positions.
    pub fn retain_matching_at(
        &mut self,
        graph: &Graph,
        position: impl Fn(NodeId) -> Option<Point>,
    ) {
        let mut edits = BTreeMap::new();
        for (id, entry) in &self.entries {
            let bounds = graph
                .edges
                .get(id)
                .filter(|edge| entry.matches(graph, edge, &position))
                .map(|edge| edge.stroke_bounds(entry.path.0.bounds));
            if bounds != Some(entry.bounds) {
                edits.insert(*id, bounds);
            }
        }
        if !edits.is_empty() {
            for (&id, &bounds) in &edits {
                if let Some(bounds) = bounds {
                    if let Some(entry) = self.entries.get_mut(&id) {
                        entry.bounds = bounds;
                    }
                } else {
                    self.entries.remove(&id);
                }
            }
            if self.entries.is_empty() {
                self.index = SpatialIndex::default();
            } else {
                self.index.update(&edits);
            }
        }
    }

    /// Borrow the installed path if it belongs to this edge at the shown positions.
    pub fn path(
        &self,
        graph: &Graph,
        edge: &Edge,
        position: impl Fn(NodeId) -> Option<Point>,
    ) -> Option<&Arc<EdgePath>> {
        let entry = self.entries.get(&edge.id)?;
        entry
            .matches(graph, edge, position)
            .then_some(&entry.path.0)
    }

    /// Query only installed override bounds. Callers resolve membership and precedence
    /// against their current scene before using a candidate.
    pub fn query(&self, area: Rect, output: &mut Vec<EdgeId>) {
        self.index.query(area, output);
    }
}

impl EdgePath {
    /// Nearest centerline point on the part of this route inside `clip`.
    pub fn nearest_point(&self, at: Point, clip: Rect) -> Option<(Point, f32)> {
        self.nearest_point_by(at, clip, |_, _| ())
            .map(|(point, distance, ())| (point, distance))
    }

    // Shared with the UI's painted centerline pick. The projection preserves
    // which segment won even when distinct segments contain the same point.
    #[doc(hidden)]
    pub fn nearest_point_by<T>(
        &self,
        at: Point,
        clip: Rect,
        locate: impl Fn(usize, f32) -> T,
    ) -> Option<(Point, f32, T)> {
        if !at.finite() || !clip.valid() {
            return None;
        }
        let max = clip.max();
        self.points
            .windows(2)
            .enumerate()
            .filter_map(|(segment, pair)| {
                let a = pair[0];
                let b = pair[1];
                let dx = f64::from(b.x) - f64::from(a.x);
                let dy = f64::from(b.y) - f64::from(a.y);
                let mut first: f64 = 0.;
                let mut last: f64 = 1.;
                for (origin, delta, min, max) in [
                    (a.x, dx, clip.origin.x, max.x),
                    (a.y, dy, clip.origin.y, max.y),
                ] {
                    if delta == 0. {
                        if origin < min || origin > max {
                            return None;
                        }
                        continue;
                    }
                    let low = (f64::from(min) - f64::from(origin)) / delta;
                    let high = (f64::from(max) - f64::from(origin)) / delta;
                    first = first.max(low.min(high));
                    last = last.min(low.max(high));
                }
                if first > last {
                    return None;
                }
                let length_squared = dx * dx + dy * dy;
                let fraction = if length_squared == 0. {
                    0.
                } else {
                    let x = f64::from(at.x) - f64::from(a.x);
                    let y = f64::from(at.y) - f64::from(a.y);
                    ((x * dx + y * dy) / length_squared).clamp(first, last)
                };
                let point = Point::new(
                    (f64::from(a.x) + dx * fraction) as f32,
                    (f64::from(a.y) + dy * fraction) as f32,
                );
                Some((point, point.distance(at), locate(segment, fraction as f32)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Node;

    #[test]
    fn overrides_are_atomic_and_reset_spatial_entries() {
        let graph = Graph::from_parts(
            [
                Node::new(1, "", Point::default()),
                Node::new(2, "", Point::new(500., 0.)),
            ],
            [Edge::new(1, 1, 2)],
        )
        .expect("graph");
        let edge = &graph.edges[&1];
        let path = EdgePolyline::new(vec![
            Point::new(0., 0.),
            Point::new(0., 300.),
            Point::new(500., 300.),
            Point::new(500., 0.),
        ])
        .expect("path");
        let mut routes = EdgeRoutes::default();
        assert!(
            routes
                .apply(
                    &graph,
                    &[(1, Some(path.clone())), (2, Some(path.clone()))],
                    |_| None
                )
                .is_err()
        );
        assert!(routes.is_empty());
        assert!(
            routes
                .apply(&graph, &[(1, Some(path.clone()))], |_| None)
                .expect("set")
        );
        let original = routes.path(&graph, edge, |_| None).expect("route").clone();
        assert_eq!(original.label, Point::new(250., 300.));
        assert!(
            !routes
                .apply(&graph, &[(1, Some(path))], |_| None)
                .expect("no-op")
        );
        assert!(Arc::ptr_eq(
            &original,
            routes.path(&graph, edge, |_| None).expect("same route")
        ));
        let mut hits = Vec::new();
        let area = Rect::new(245., 295., 10., 10.);
        routes.query(area, &mut hits);
        assert_eq!(hits, [1]);
        assert!(routes.apply(&graph, &[(1, None)], |_| None).expect("reset"));
        routes.query(area, &mut hits);
        assert!(hits.is_empty());
    }

    #[test]
    fn rejects_invalid_samples_and_projects_only_onto_visible_segments() {
        assert!(EdgePolyline::new(vec![Point::default(); 2]).is_err());
        assert!(EdgePolyline::new(vec![Point::default(), Point::new(f32::NAN, 1.)]).is_err());
        let path = EdgePolyline::new(vec![
            Point::new(-2., 2.),
            Point::new(-2., 2.),
            Point::new(4., 2.),
        ])
        .expect("path");
        assert_eq!(path.0.points.len(), 2);
        let clip = Rect::new(0., 0., 3., 3.);
        assert_eq!(
            path.0.nearest_point(Point::new(-1., 2.), clip),
            Some((Point::new(0., 2.), 1.))
        );
        assert_eq!(
            path.0
                .nearest_point_by(Point::new(-1., 2.), clip, |i, t| (i, t)),
            Some((Point::new(0., 2.), 1., (0, 1. / 3.)))
        );
        assert_eq!(
            path.0
                .nearest_point(Point::new(1., 2.), Rect::new(0., 0., 3., 1.)),
            None
        );
    }

    #[test]
    fn crossing_projection_keeps_the_first_equally_near_segment() {
        let path = EdgePolyline::new(vec![
            Point::new(0., 0.),
            Point::new(4., 4.),
            Point::new(0., 4.),
            Point::new(4., 0.),
        ])
        .expect("route");
        let at = Point::new(2., 2.);
        let clip = Rect::new(0., 0., 4., 4.);
        assert_eq!(
            path.0.nearest_point_by(at, clip, |i, t| (i, t)),
            Some((at, 0., (0, 0.5)))
        );
    }

    #[test]
    fn endpoint_change_evicts_only_the_routes_that_lost_their_binding() {
        let mut graph = Graph::from_parts(
            [
                Node::new(1, "", Point::default()),
                Node::new(2, "", Point::new(500., 0.)),
                Node::new(3, "", Point::new(900., 0.)),
            ],
            [Edge::new(1, 1, 2), Edge::new(2, 2, 3)],
        )
        .expect("graph");
        let mut routes = EdgeRoutes::default();
        let changes: Vec<_> = graph
            .edges
            .values()
            .map(|edge| {
                let path = EdgePath::new(&graph, edge, None, None).expect("path");
                (
                    edge.id,
                    Some(EdgePolyline::new(path.points).expect("host path")),
                )
            })
            .collect();
        routes
            .apply(&graph, &changes, |_| None)
            .expect("install paths");
        let unaffected = routes
            .path(&graph, &graph.edges[&2], |_| None)
            .expect("route")
            .clone();
        graph.nodes.get_mut(&1).expect("node").pos.y = 20.;
        routes.retain_matching(&graph);
        assert!(routes.path(&graph, &graph.edges[&1], |_| None).is_none());
        assert!(Arc::ptr_eq(
            &unaffected,
            routes
                .path(&graph, &graph.edges[&2], |_| None)
                .expect("same route")
        ));
    }

    #[test]
    fn width_changes_reindex_the_same_host_route() {
        let mut graph = Graph::from_parts(
            [
                Node::new(1, "", Point::default()),
                Node::new(2, "", Point::new(500., 0.)),
            ],
            [Edge::new(1, 1, 2)],
        )
        .expect("graph");
        let route = EdgePath::new(&graph, &graph.edges[&1], None, None).expect("path");
        let area = Rect::between(
            route.label + Point::new(0., 8.),
            route.label + Point::new(0., 8.),
        );
        let path = EdgePolyline::new(route.points).expect("host path");
        let mut routes = EdgeRoutes::default();
        routes
            .apply(&graph, &[(1, Some(path.clone()))], |_| None)
            .expect("set");
        let mut ids = Vec::new();
        routes.query(area, &mut ids);
        assert!(ids.is_empty());

        graph.edges.get_mut(&1).expect("edge").stroke_width = crate::EdgeStrokeWidth::new(20.);
        routes.retain_matching(&graph);
        routes.query(area, &mut ids);
        assert_eq!(ids, [1]);
        assert!(Arc::ptr_eq(
            &path.0,
            routes
                .path(&graph, &graph.edges[&1], |_| None)
                .expect("same host route")
        ));

        graph.edges.get_mut(&1).expect("edge").stroke_width = None;
        routes.retain_matching(&graph);
        routes.query(area, &mut ids);
        assert!(ids.is_empty());
    }
}
