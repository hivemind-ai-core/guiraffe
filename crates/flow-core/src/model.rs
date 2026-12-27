//! Serializable document. Validate untrusted/deserialized documents before use.
use crate::{AxisLock, MarkerShape, Point, Rect, StrokeStyle};
use guiraffe_geometry::Point as GeoPoint;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::{Arc, OnceLock};

pub type NodeId = u64;
pub type EdgeId = u64;

/// Immutable, cheaply cloned text for handle ids and node types.
///
/// The defaults used by [`Node::new`] and [`Edge::new`] (`"in"`, `"out"`,
/// `"default"`) share one process-wide allocation, so a default document stores
/// no per-node or per-edge string bytes for them. Serializes as a plain string.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(Arc<str>);

impl Name {
    fn common() -> &'static [Arc<str>; 4] {
        static COMMON: OnceLock<[Arc<str>; 4]> = OnceLock::new();
        COMMON.get_or_init(|| ["".into(), "in".into(), "out".into(), "default".into()])
    }
    fn interned(text: &str) -> Option<Self> {
        Self::common()
            .iter()
            .find(|common| ***common == *text)
            .map(|common| Self(common.clone()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl Default for Name {
    fn default() -> Self {
        Self::from("")
    }
}
impl From<&str> for Name {
    fn from(text: &str) -> Self {
        Self::interned(text).unwrap_or_else(|| Self(text.into()))
    }
}
impl From<&String> for Name {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}
impl From<String> for Name {
    fn from(text: String) -> Self {
        Self::interned(&text).unwrap_or_else(|| Self(text.into()))
    }
}
impl From<Name> for String {
    fn from(name: Name) -> Self {
        name.as_str().to_owned()
    }
}
impl std::ops::Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
impl std::borrow::Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}
impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        *self.0 == *other
    }
}
impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        *self.0 == **other
    }
}
impl PartialEq<String> for Name {
    fn eq(&self, other: &String) -> bool {
        *self.0 == **other
    }
}
impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}
impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&*self.0, f)
    }
}
impl Serialize for Name {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

/// Copy-on-write handle list. Nodes built by [`Node::new`] share one default
/// `in`/`out` list; mutable access (`push`, indexing, `iter_mut`) clones it first.
#[derive(Clone)]
pub struct Handles(Arc<Vec<Handle>>);

impl Handles {
    fn defaults() -> Self {
        static DEFAULT: OnceLock<Arc<Vec<Handle>>> = OnceLock::new();
        Self(
            DEFAULT
                .get_or_init(|| {
                    Arc::new(vec![
                        Handle::new("in", HandleKind::Target, Side::Left),
                        Handle::new("out", HandleKind::Source, Side::Right),
                    ])
                })
                .clone(),
        )
    }
    /// Whether both lists share storage (no copy-on-write happened since a clone).
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Default for Handles {
    fn default() -> Self {
        Self(Arc::new(Vec::new()))
    }
}
impl PartialEq for Handles {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}
impl std::fmt::Debug for Handles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}
impl std::ops::Deref for Handles {
    type Target = Vec<Handle>;
    fn deref(&self) -> &Vec<Handle> {
        &self.0
    }
}
impl std::ops::DerefMut for Handles {
    fn deref_mut(&mut self) -> &mut Vec<Handle> {
        Arc::make_mut(&mut self.0)
    }
}
impl From<Vec<Handle>> for Handles {
    fn from(handles: Vec<Handle>) -> Self {
        Self(Arc::new(handles))
    }
}
impl From<Handles> for Vec<Handle> {
    fn from(handles: Handles) -> Self {
        Arc::unwrap_or_clone(handles.0)
    }
}
impl FromIterator<Handle> for Handles {
    fn from_iter<I: IntoIterator<Item = Handle>>(iter: I) -> Self {
        Self(Arc::new(iter.into_iter().collect()))
    }
}
impl<'a> IntoIterator for &'a Handles {
    type Item = &'a Handle;
    type IntoIter = std::slice::Iter<'a, Handle>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl Serialize for Handles {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for Handles {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<Handle>::deserialize(deserializer).map(Self::from)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}
impl Side {
    pub fn direction(self) -> Point {
        match self {
            Self::Left => Point::new(-1., 0.),
            Self::Right => Point::new(1., 0.),
            Self::Top => Point::new(0., -1.),
            Self::Bottom => Point::new(0., 1.),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandleKind {
    Source,
    Target,
}
/// A theme palette colour, by the palette's names (`guiraffe_core::ColorName`); one byte, so
/// colouring edges and ports costs a document nothing. Flow shades it for the scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hue {
    Dark,
    Gray,
    Red,
    Pink,
    Grape,
    Violet,
    Indigo,
    Blue,
    Cyan,
    Teal,
    Green,
    Lime,
    Yellow,
    Orange,
}
impl Hue {
    pub const ALL: [Hue; 14] = [
        Self::Dark,
        Self::Gray,
        Self::Red,
        Self::Pink,
        Self::Grape,
        Self::Violet,
        Self::Indigo,
        Self::Blue,
        Self::Cyan,
        Self::Teal,
        Self::Green,
        Self::Lime,
        Self::Yellow,
        Self::Orange,
    ];
    /// The palette name, as `guiraffe_core::ColorName::name` spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Gray => "gray",
            Self::Red => "red",
            Self::Pink => "pink",
            Self::Grape => "grape",
            Self::Violet => "violet",
            Self::Indigo => "indigo",
            Self::Blue => "blue",
            Self::Cyan => "cyan",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Lime => "lime",
            Self::Yellow => "yellow",
            Self::Orange => "orange",
        }
    }
    /// The hue a palette name names, ignoring case.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|hue| hue.name().eq_ignore_ascii_case(name))
    }
}
/// How a port is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortRing {
    /// A filled dot.
    #[default]
    Dot,
    /// A ring, hollow until the port is connected or hovered, then filled.
    Ring,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handle {
    pub id: Name,
    pub kind: HandleKind,
    pub side: Side,
    pub offset: f32,
    /// A theme palette colour, shaded for the scheme; `None` uses the theme's accent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Hue>,
    /// Filled ([`PortRing::Dot`]) or hollow until connected ([`PortRing::Ring`]), whatever
    /// the [`Handle::shape`].
    #[serde(default, skip_serializing_if = "is_default")]
    pub ring: PortRing,
    /// The marker's outline: a circle (the default), square, diamond or triangle, so a
    /// port's kind reads by shape as well as colour. A triangle points the way the signal
    /// flows: out of the node from a source, into it at a target. Picking follows the shape.
    #[serde(default, skip_serializing_if = "is_default")]
    pub shape: MarkerShape,
    /// Shown when the pointer rests on the port, such as its channel layout or range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<Name>,
    /// Shown but not connectable: drawn muted, refuses connections (gestures, drops and
    /// [`Graph::validate_connection`]) and is not an open input ([`Graph::open_inputs`]).
    /// Edges already on the port are kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub display_only: bool,
}
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
impl Handle {
    pub fn new(id: impl Into<Name>, kind: HandleKind, side: Side) -> Self {
        Self {
            id: id.into(),
            kind,
            side,
            offset: 0.5,
            color: None,
            ring: PortRing::Dot,
            shape: MarkerShape::Circle,
            tooltip: None,
            display_only: false,
        }
    }
    /// This port in a theme palette colour (see [`Handle::color`]).
    pub fn with_color(mut self, color: Hue) -> Self {
        self.color = Some(color);
        self
    }
    pub fn with_ring(mut self, ring: PortRing) -> Self {
        self.ring = ring;
        self
    }
    /// This port drawn as `shape` (see [`Handle::shape`]).
    pub fn with_shape(mut self, shape: MarkerShape) -> Self {
        self.shape = shape;
        self
    }
    /// The way the port's signal flows, the direction a triangle points: outward from a
    /// source, inward at a target.
    pub fn facing(&self) -> Point {
        let d = self.side.direction();
        match self.kind {
            HandleKind::Source => d,
            HandleKind::Target => Point::new(-d.x, -d.y),
        }
    }
    /// Whether world point `at` picks this port on a node at `rect`, the marker scaled to
    /// nominal `size` (a circle's radius): the hit area follows the shape.
    pub fn hit(&self, rect: Rect, size: f32, at: Point) -> bool {
        let (centre, facing) = (self.position(rect), self.facing());
        self.shape.contains(
            GeoPoint::new(centre.x, centre.y),
            size,
            GeoPoint::new(facing.x, facing.y),
            GeoPoint::new(at.x, at.y),
        )
    }
    pub fn with_tooltip(mut self, tooltip: impl Into<Name>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    /// Marks this port shown but not connectable (see [`Handle::display_only`]), such as an
    /// implicit input the host drives itself.
    pub fn display_only(mut self, display_only: bool) -> Self {
        self.display_only = display_only;
        self
    }
    /// Whether connections may start or end at this port: not [`Handle::display_only`].
    pub fn connectable(&self) -> bool {
        !self.display_only
    }
    pub fn position(&self, rect: Rect) -> Point {
        match self.side {
            Side::Left => rect.origin + Point::new(0., rect.size.y * self.offset),
            Side::Right => rect.origin + Point::new(rect.size.x, rect.size.y * self.offset),
            Side::Top => rect.origin + Point::new(rect.size.x * self.offset, 0.),
            Side::Bottom => rect.origin + Point::new(rect.size.x * self.offset, rect.size.y),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub pos: Point,
    pub size: Point,
    pub data: serde_json::Value,
    pub node_type: Name,
    pub parent: Option<NodeId>,
    pub selected: bool,
    pub draggable: bool,
    pub handles: Handles,
    /// Axis lock for moves of this node; `None` uses the graph's [`Graph::axis_lock`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_lock: Option<AxisLock>,
    /// The frame Flow draws around the node's renderer.
    #[serde(default, skip_serializing_if = "is_default")]
    pub frame: NodeFrame,
}
/// Which nodes a canvas draws faded, so a hovered signal path stays bright and the rest
/// recede. View state: never in the document, the scene or the undo history, so changing it
/// moves and lays out nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NodeEmphasis {
    /// Every node drawn normally.
    #[default]
    None,
    /// These nodes fade; the rest are drawn normally.
    Dim(BTreeSet<NodeId>),
    /// Only these nodes stay bright; every other node fades.
    Focus(BTreeSet<NodeId>),
}
impl NodeEmphasis {
    /// Whether `node` is drawn faded.
    pub fn is_dimmed(&self, node: NodeId) -> bool {
        match self {
            Self::None => false,
            Self::Dim(nodes) => nodes.contains(&node),
            Self::Focus(nodes) => !nodes.contains(&node),
        }
    }
}
/// The frame Flow draws around a node: a surface fill and a border (accent when selected).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeFrame {
    /// Corners of the theme's default radius.
    #[default]
    Rounded,
    /// Fully rounded ends, for terminals and small nodes.
    Pill,
    /// No frame: the renderer draws the whole node. Selection is shown by the renderer.
    None,
}
impl Node {
    pub fn new(id: NodeId, label: impl Into<String>, pos: Point) -> Self {
        Self {
            id,
            pos,
            size: Point::new(160., 72.),
            data: serde_json::Value::String(label.into()),
            node_type: "default".into(),
            parent: None,
            selected: false,
            draggable: true,
            handles: Handles::defaults(),
            axis_lock: None,
            frame: NodeFrame::Rounded,
        }
    }
    /// Coordinates are absolute world coordinates, including for children.
    pub fn rect(&self) -> Rect {
        Rect {
            origin: self.pos,
            size: self.size,
        }
    }
    pub fn label(&self) -> &str {
        self.data.as_str().unwrap_or(&self.node_type)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeType {
    #[default]
    Bezier,
    SmoothStep,
    Step,
    Straight,
    OrthogonalHorizontal,
    OrthogonalVertical,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Marker {
    #[default]
    None,
    Arrow,
    ArrowClosed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub node: NodeId,
    pub handle: Name,
}
impl Endpoint {
    pub fn new(node: NodeId, handle: impl Into<Name>) -> Self {
        Self {
            node,
            handle: handle.into(),
        }
    }
}

/// A finite positive edge stroke width in world units. The optional form occupies
/// the same space as an `f32`, keeping the default edge compact in dense graphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeStrokeWidth(NonZeroU32);

impl EdgeStrokeWidth {
    /// Validate a width. Invalid inputs return `None` and can use the default width.
    pub fn new(width: f32) -> Option<Self> {
        if width.is_finite() && width > 0. {
            NonZeroU32::new(width.to_bits()).map(Self)
        } else {
            None
        }
    }

    /// The authored width before the renderer applies its upper limit.
    pub fn get(self) -> f32 {
        f32::from_bits(self.0.get())
    }
}

impl Serialize for EdgeStrokeWidth {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f32(self.get())
    }
}

impl<'de> Deserialize<'de> for EdgeStrokeWidth {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(f32::deserialize(deserializer)?).ok_or_else(|| {
            serde::de::Error::custom("edge stroke width must be finite and positive")
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub id: EdgeId,
    pub source: Endpoint,
    pub target: Endpoint,
    pub edge_type: EdgeType,
    pub label: String,
    pub animated: bool,
    pub marker_start: Marker,
    pub marker_end: Marker,
    /// Line pattern (moving along the edge when [`Edge::animated`]); `None` uses the graph's
    /// [`Graph::edge_stroke`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<StrokeStyle>,
    /// Stroke width in pixels at zoom 1, capped at 64. `None` uses 1.5 px.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<EdgeStrokeWidth>,
    /// A theme palette colour; `None` is the theme's dimmed edge colour. A selected edge is
    /// drawn in the accent whatever its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Hue>,
}
impl Edge {
    const MAX_STROKE_WIDTH: f32 = 64.;
    const DEFAULT_STROKE_WIDTH: f32 = 1.5;

    /// The validated stroke width in world units.
    pub fn resolved_stroke_width(&self) -> f32 {
        self.stroke_width
            .map_or(Self::DEFAULT_STROKE_WIDTH, |width| {
                width.get().min(Self::MAX_STROKE_WIDTH)
            })
    }

    /// Expand existing route bounds conservatively for a wider stroke's miter joins.
    #[doc(hidden)]
    pub fn stroke_bounds(&self, bounds: Rect) -> Rect {
        let padding = self.stroke_padding();
        if padding > 0. {
            bounds.expand(padding)
        } else {
            bounds
        }
    }

    /// The centerline hit radius, keeping the hit target at least as large as before.
    #[doc(hidden)]
    pub fn stroke_pick_radius(&self, tolerance: f32) -> f32 {
        let width = self.resolved_stroke_width();
        if width > Self::DEFAULT_STROKE_WIDTH {
            tolerance.max(width / 2.)
        } else {
            tolerance
        }
    }

    pub(crate) fn stroke_padding(&self) -> f32 {
        let width = self.resolved_stroke_width();
        if width > Self::DEFAULT_STROKE_WIDTH {
            width * 2.
        } else {
            0.
        }
    }

    pub fn new(id: EdgeId, source: NodeId, target: NodeId) -> Self {
        Self {
            id,
            source: Endpoint::new(source, "out"),
            target: Endpoint::new(target, "in"),
            edge_type: EdgeType::Bezier,
            label: String::new(),
            animated: false,
            marker_start: Marker::None,
            marker_end: Marker::ArrowClosed,
            stroke: None,
            stroke_width: None,
            color: None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: imbl::OrdMap<NodeId, Node>,
    pub edges: imbl::OrdMap<EdgeId, Edge>,
    /// High-water mark; never rewound by undo, serialized even after edge deletion.
    #[serde(default)]
    pub edge_id_high_water: EdgeId,
    /// Default axis lock for node moves (a node's own [`Node::axis_lock`] wins).
    #[serde(default)]
    pub axis_lock: AxisLock,
    /// Default line pattern for edges (an edge's own [`Edge::stroke`] wins).
    #[serde(default)]
    pub edge_stroke: StrokeStyle,
    /// Draw no edge markers, whatever each edge's [`Edge::marker_start`] and
    /// [`Edge::marker_end`] say: for graphs whose direction is plain from their ports.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_markers: bool,
}
impl Graph {
    /// The axis lock that applies to moving `node`.
    pub fn axis_lock_of(&self, node: NodeId) -> AxisLock {
        self.nodes
            .get(&node)
            .and_then(|n| n.axis_lock)
            .unwrap_or(self.axis_lock)
    }
    /// The line pattern `edge` is painted with.
    pub fn stroke_of(&self, edge: &Edge) -> StrokeStyle {
        edge.stroke.unwrap_or(self.edge_stroke)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlowError {
    InvalidGeometry,
    DuplicateId,
    MissingNode(NodeId),
    MissingHandle(Endpoint),
    WrongHandleDirection,
    ParentCycle,
    SelfConnection,
    DuplicateConnection,
    /// A connection to or from a [`Handle::display_only`] port.
    DisplayOnlyPort(Endpoint),
    Cycle,
    Rejected(String),
}
impl std::fmt::Display for FlowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FlowError {}
#[derive(Clone, Copy, Debug)]
pub struct ConnectionPolicy {
    pub allow_self: bool,
    pub allow_parallel: bool,
    pub allow_cycles: bool,
}
impl Default for ConnectionPolicy {
    fn default() -> Self {
        Self {
            allow_self: false,
            allow_parallel: false,
            allow_cycles: true,
        }
    }
}
/// Application-specific semantic validation, after structural validation.
pub trait ConnectionValidator {
    fn validate(
        &self,
        graph: &Graph,
        source: &Endpoint,
        target: &Endpoint,
    ) -> Result<(), FlowError>;
}
impl<F> ConnectionValidator for F
where
    F: Fn(&Graph, &Endpoint, &Endpoint) -> Result<(), FlowError>,
{
    fn validate(&self, g: &Graph, s: &Endpoint, t: &Endpoint) -> Result<(), FlowError> {
        self(g, s, t)
    }
}
/// Bulk-load a persistent map with densely packed leaves.
///
/// `imbl::OrdMap` is a B+ tree with fixed 16-entry leaves that split at the
/// median, so inserting ascending keys leaves every leaf half full: twice the
/// entry size per key. The first pass inserts every second sorted key, so each
/// half-full leaf spans exactly 16 keys of the sorted input. The second pass
/// fills those gaps without splitting, so leaves end full. A changed `imbl`
/// node width affects only the density (`tests/memory.rs` locks it); the map is
/// the same.
fn packed<V: Clone>(
    values: impl IntoIterator<Item = V>,
    key: impl Fn(&V) -> u64,
) -> Result<imbl::OrdMap<u64, V>, FlowError> {
    let mut values: Vec<V> = values.into_iter().collect();
    values.sort_unstable_by_key(&key);
    if values.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
        return Err(FlowError::DuplicateId);
    }
    let mut slots: Vec<Option<V>> = values.into_iter().map(Some).collect();
    let mut map = imbl::OrdMap::new();
    for slot in slots.iter_mut().step_by(2) {
        if let Some(value) = slot.take() {
            map.insert(key(&value), value);
        }
    }
    for value in slots.into_iter().flatten() {
        map.insert(key(&value), value);
    }
    Ok(map)
}

impl Graph {
    pub fn from_parts(
        nodes: impl IntoIterator<Item = Node>,
        edges: impl IntoIterator<Item = Edge>,
    ) -> Result<Self, FlowError> {
        let mut graph = Self {
            nodes: packed(nodes, |node| node.id)?,
            ..Self::default()
        };
        graph.edges = packed(edges, |edge| edge.id)?;
        graph.edge_id_high_water = graph.edges.keys().next_back().copied().unwrap_or(0);
        graph.validate()?;
        Ok(graph)
    }
    pub fn handle(&self, endpoint: &Endpoint) -> Result<(&Node, &Handle), FlowError> {
        let node = self
            .nodes
            .get(&endpoint.node)
            .ok_or(FlowError::MissingNode(endpoint.node))?;
        let handle = Self::node_handle(node, endpoint)?;
        Ok((node, handle))
    }
    pub(crate) fn node_handle<'a>(
        node: &'a Node,
        endpoint: &Endpoint,
    ) -> Result<&'a Handle, FlowError> {
        node.handles
            .iter()
            .find(|h| h.id == endpoint.handle)
            .ok_or_else(|| FlowError::MissingHandle(endpoint.clone()))
    }
    pub fn validate(&self) -> Result<(), FlowError> {
        self.validated_node_index().map(|_| ())
    }
    pub(crate) fn validated_node_index(&self) -> Result<BTreeMap<NodeId, &Node>, FlowError> {
        // Bulk validation uses a transient read index, avoiding repeated persistent-tree walks.
        let nodes: BTreeMap<_, _> = self.nodes.iter().map(|(id, node)| (*id, node)).collect();
        for (id, node) in &nodes {
            if *id != node.id {
                return Err(FlowError::DuplicateId);
            }
            if !node.rect().valid() || node.size.x <= 0. || node.size.y <= 0. {
                return Err(FlowError::InvalidGeometry);
            }
            let mut handles = BTreeSet::new();
            for (index, h) in node.handles.iter().enumerate() {
                let duplicate = if node.handles.len() <= 8 {
                    node.handles[..index].iter().any(|prior| prior.id == h.id)
                } else {
                    !handles.insert(&h.id)
                };
                if duplicate {
                    return Err(FlowError::DuplicateId);
                }
                if !h.offset.is_finite() || !(0. ..=1.).contains(&h.offset) {
                    return Err(FlowError::InvalidGeometry);
                }
            }
        }
        // Three-color traversal visits every parent chain once, including deep hierarchies.
        let mut complete = BTreeSet::new();
        for (&id, node) in nodes.iter().filter(|(_, node)| node.parent.is_some()) {
            let mut visiting = BTreeSet::from([id]);
            let mut next = node.parent;
            while let Some(current) = next {
                if complete.contains(&current) {
                    break;
                }
                if !visiting.insert(current) {
                    return Err(FlowError::ParentCycle);
                }
                next = nodes
                    .get(&current)
                    .ok_or(FlowError::MissingNode(current))?
                    .parent;
            }
            complete.extend(visiting);
        }
        if self.bounds().is_some_and(|bounds| !bounds.valid()) {
            return Err(FlowError::InvalidGeometry);
        }
        for (id, edge) in &self.edges {
            if *id != edge.id {
                return Err(FlowError::DuplicateId);
            }
            for (endpoint, kind) in [
                (&edge.source, HandleKind::Source),
                (&edge.target, HandleKind::Target),
            ] {
                let node = nodes
                    .get(&endpoint.node)
                    .ok_or(FlowError::MissingNode(endpoint.node))?;
                if Self::node_handle(node, endpoint)?.kind != kind {
                    return Err(FlowError::WrongHandleDirection);
                }
            }
        }
        Ok(nodes)
    }
    fn validate_endpoints(&self, source: &Endpoint, target: &Endpoint) -> Result<(), FlowError> {
        let source_handle = self.handle(source)?.1;
        let target_handle = self.handle(target)?.1;
        if source_handle.kind != HandleKind::Source || target_handle.kind != HandleKind::Target {
            return Err(FlowError::WrongHandleDirection);
        }
        for (endpoint, handle) in [(source, source_handle), (target, target_handle)] {
            if handle.display_only {
                return Err(FlowError::DisplayOnlyPort(endpoint.clone()));
            }
        }
        Ok(())
    }
    /// Node `node`'s open inputs: its connectable target ports with no edge, in port order.
    /// [`Handle::display_only`] ports are never open. Empty for an unknown node. Scans the
    /// edges; [`Scene::open_inputs`](crate::Scene::open_inputs) uses the incidence index.
    pub fn open_inputs(&self, node: NodeId) -> impl Iterator<Item = &Handle> + '_ {
        let edges = &self.edges;
        self.nodes
            .get(&node)
            .into_iter()
            .flat_map(|n| n.handles.iter())
            .filter(move |h| {
                h.kind == HandleKind::Target
                    && h.connectable()
                    && !edges
                        .values()
                        .any(|e| e.target.node == node && e.target.handle == h.id)
            })
    }
    pub fn validate_connection(
        &self,
        source: &Endpoint,
        target: &Endpoint,
        policy: ConnectionPolicy,
    ) -> Result<(), FlowError> {
        self.validate_endpoints(source, target)?;
        if !policy.allow_self && source.node == target.node {
            return Err(FlowError::SelfConnection);
        }
        if !policy.allow_parallel
            && self
                .edges
                .values()
                .any(|e| &e.source == source && &e.target == target)
        {
            return Err(FlowError::DuplicateConnection);
        }
        if !policy.allow_cycles {
            let mut adjacency: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
            for e in self.edges.values() {
                adjacency
                    .entry(e.source.node)
                    .or_default()
                    .push(e.target.node);
            }
            let mut seen = BTreeSet::new();
            let mut stack = vec![target.node];
            while let Some(id) = stack.pop() {
                if id == source.node {
                    return Err(FlowError::Cycle);
                }
                if seen.insert(id)
                    && let Some(next) = adjacency.get(&id)
                {
                    stack.extend(next);
                }
            }
        }
        Ok(())
    }
    pub fn bounds(&self) -> Option<Rect> {
        self.nodes.values().map(Node::rect).reduce(Rect::union)
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn packed_maps_match_sequential_insertion_for_any_order() {
        for len in [
            0_u64, 1, 2, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 66, 129, 2_113, 5_000,
        ] {
            // A deterministic permutation: 7919 is prime and larger than every length.
            let keys = (0..len).map(|i| (i * 7_919) % len.max(1));
            let map = packed(keys.map(|k| (k, k * 3)), |(k, _)| *k).expect("unique keys");
            let expected: imbl::OrdMap<u64, (u64, u64)> =
                (0..len).map(|k| (k, (k, k * 3))).collect();
            assert_eq!(map, expected, "len {len}");
            assert_eq!(map.len() as u64, len);
        }
        assert_eq!(
            packed([(4, 0), (1, 0), (4, 1)], |(k, _)| *k),
            Err(FlowError::DuplicateId)
        );
    }

    #[test]
    fn names_intern_defaults_and_compare_as_text() {
        let a = Name::from("out");
        let b = Name::from(String::from("out"));
        assert!(Arc::ptr_eq(&a.0, &b.0));
        assert_eq!(a, "out");
        assert_eq!(Name::from("custom"), *"custom");
        assert_eq!(format!("{a:?} {a}"), "\"out\" out");
        let json = serde_json::to_string(&Endpoint::new(3, "in")).expect("serialize");
        assert_eq!(json, r#"{"node":3,"handle":"in"}"#);
        let back: Endpoint = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, Endpoint::new(3, "in"));
        assert!(Arc::ptr_eq(&back.handle.0, &Name::from("in").0));
    }

    fn gated() -> Graph {
        let mut envelope = Node::new(2, "Envelope", Point::new(300., 0.));
        envelope.handles.push(
            Handle::new("notes", HandleKind::Target, Side::Left)
                .display_only(true)
                .with_tooltip("Gated by the voice's notes"),
        );
        Graph::from_parts([Node::new(1, "Osc", Point::default()), envelope], []).expect("graph")
    }

    #[test]
    fn display_only_ports_refuse_connections_and_are_never_open() {
        let graph = gated();
        let notes = Endpoint::new(2, "notes");
        assert_eq!(
            graph.validate_connection(
                &Endpoint::new(1, "out"),
                &notes,
                ConnectionPolicy::default()
            ),
            Err(FlowError::DisplayOnlyPort(notes.clone()))
        );
        assert_eq!(
            graph.validate_connection(
                &Endpoint::new(1, "out"),
                &Endpoint::new(2, "in"),
                ConnectionPolicy::default()
            ),
            Ok(())
        );
        let open: Vec<&str> = graph.open_inputs(2).map(|h| h.id.as_str()).collect();
        assert_eq!(open, ["in"]);
        let mut scene_graph = graph.clone();
        scene_graph.edges.insert(1, Edge::new(1, 1, 2));
        assert_eq!(scene_graph.open_inputs(2).count(), 0);
        let scene = crate::Scene::new(scene_graph).expect("scene");
        assert_eq!(scene.open_inputs(2).count(), 0);
        assert_eq!(
            crate::Scene::new(graph)
                .expect("scene")
                .open_inputs(2)
                .count(),
            1
        );
        assert_eq!(gated().open_inputs(99).count(), 0);
    }

    #[test]
    fn a_display_only_source_cannot_start_a_connection() {
        let mut osc = Node::new(1, "Osc", Point::default());
        osc.handles[1] = Handle::new("out", HandleKind::Source, Side::Right).display_only(true);
        let graph =
            Graph::from_parts([osc, Node::new(2, "B", Point::new(300., 0.))], []).expect("graph");
        assert_eq!(
            graph.validate_connection(
                &Endpoint::new(1, "out"),
                &Endpoint::new(2, "in"),
                ConnectionPolicy::default()
            ),
            Err(FlowError::DisplayOnlyPort(Endpoint::new(1, "out")))
        );
    }

    #[test]
    fn display_only_round_trips_and_is_omitted_when_off() {
        let port = Handle::new("notes", HandleKind::Target, Side::Left);
        let off = serde_json::to_string(&port).expect("serialize");
        assert!(!off.contains("display_only"));
        let on = serde_json::to_string(&port.clone().display_only(true)).expect("serialize");
        let back: Handle = serde_json::from_str(&on).expect("deserialize");
        assert!(back.display_only && !back.connectable());
        let old: Handle = serde_json::from_str(&off).expect("deserialize");
        assert!(old.connectable());
    }
}
