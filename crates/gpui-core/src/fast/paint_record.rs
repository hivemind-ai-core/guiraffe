// Modified by Longbridge for gpui-fast.
//! Paint kept by an element from one frame to the next.
//!
//! A [`PaintRecord`] holds what a closure painted: its primitives, layers and
//! clips, as they went into the scene. [`Window::replay_paint`] puts them in
//! the scene again without running the closure: no shaping, no path building,
//! no per-item logic, only the primitives copied. A canvas with many items
//! keeps one record per group of items and paints again only the groups that
//! changed; see GUIraffe's `CachedCanvas`.
//!
//! A record stands where it was painted. It refuses to be replayed under
//! another scale factor, content mask or element opacity than it was
//! recorded with, since those are baked into its primitives; the element
//! itself keeps track of its own origin.
//!
//! The record owns copies of what was painted, so it is not tied to a frame
//! (as `Window::reuse_paint` ranges are): it stays good across frames that
//! replayed the view around it whole, or skipped it.

use crate::{
    Bounds, ContentMask, Path, Pixels, Point, ScaledPixels, Window,
    scene::{PaintOperation, Primitive, Scene},
};

/// What a closure painted, to be painted again unchanged. See the
/// [module docs](self) and [`Window::record_paint`].
#[derive(Default)]
pub struct PaintRecord {
    operations: Vec<PaintOperation>,
    stamp: Option<Stamp>,
    /// Set when recorded with [`Window::record_paint_in`]: the mask it was
    /// recorded under, which replays clip to the current mask.
    region: Option<Bounds<Pixels>>,
    /// The record's paths as last moved by [`Window::replay_paint_at`], two
    /// sets used in turn: the set two frames old is no longer in any scene,
    /// so its vertices are moved in place rather than copied.
    moved_paths: [Vec<Path<ScaledPixels>>; 2],
    /// The record's quad batches as last moved, used in turn as the paths
    /// are: a buffer two frames old is refilled in place.
    moved_quads: [Vec<std::sync::Arc<Vec<crate::Quad>>>; 2],
    turn: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    scale_factor: f32,
    content_mask: ContentMask<Pixels>,
    opacity: f32,
}

impl std::fmt::Debug for PaintRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintRecord")
            .field("operations", &self.operations.len())
            .field("recorded", &self.stamp.is_some())
            .finish()
    }
}

impl PaintRecord {
    /// An empty record that has never been painted; it replays nothing and
    /// [`Window::replay_paint`] refuses it.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many scene operations (primitives, layer starts and ends, clips)
    /// the record holds.
    pub fn len(&self) -> usize {
        self.operations.len()
    }

    /// Whether the record holds nothing.
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    /// Whether the record has been painted at all (it may have painted
    /// nothing).
    pub fn is_recorded(&self) -> bool {
        self.stamp.is_some()
    }

    /// Forgets what was recorded; the next replay is refused. Keeps the
    /// buffer, so recording again doesn't allocate.
    pub fn clear(&mut self) {
        self.operations.clear();
        self.stamp = None;
        self.region = None;
    }
}

fn stamp(window: &Window) -> Stamp {
    Stamp {
        scale_factor: window.scale_factor(),
        content_mask: window.content_mask(),
        opacity: window.element_opacity(),
    }
}

pub(crate) fn copy(operation: &PaintOperation) -> PaintOperation {
    match operation {
        PaintOperation::Primitive(primitive) => PaintOperation::Primitive(primitive.clone()),
        PaintOperation::StartLayer(bounds) => PaintOperation::StartLayer(*bounds),
        PaintOperation::EndLayer => PaintOperation::EndLayer,
        PaintOperation::FastRoundedClip(clip) => PaintOperation::FastRoundedClip(*clip),
        PaintOperation::Quads(run) => PaintOperation::Quads(run.clone()),
    }
}

impl Clone for PaintRecord {
    fn clone(&self) -> Self {
        PaintRecord {
            operations: self.operations.iter().map(copy).collect(),
            stamp: self.stamp,
            region: self.region,
            moved_paths: Default::default(),
            moved_quads: Default::default(),
            turn: 0,
        }
    }
}

fn moved_bounds(bounds: Bounds<ScaledPixels>, delta: Point<ScaledPixels>) -> Bounds<ScaledPixels> {
    Bounds {
        origin: bounds.origin + delta,
        size: bounds.size,
    }
}

/// Clips `primitive` to `mask` as well as its own mask.
fn clip(primitive: &mut Primitive, mask: &Bounds<ScaledPixels>) {
    let own = match primitive {
        Primitive::Shadow(p) => &mut p.content_mask,
        Primitive::Quad(p) => &mut p.content_mask,
        Primitive::Path(p) => &mut p.content_mask,
        Primitive::Underline(p) => &mut p.content_mask,
        Primitive::MonochromeSprite(p) => &mut p.content_mask,
        Primitive::SubpixelSprite(p) => &mut p.content_mask,
        Primitive::PolychromeSprite(p) => &mut p.content_mask,
        Primitive::Surface(p) => &mut p.content_mask,
    };
    own.bounds = own.bounds.intersect(mask);
}

fn insert(scene: &mut Scene, operation: &PaintOperation) {
    match operation {
        PaintOperation::Primitive(primitive) => scene.insert_primitive(primitive.clone()),
        PaintOperation::StartLayer(bounds) => scene.push_layer(*bounds),
        PaintOperation::EndLayer => scene.pop_layer(),
        PaintOperation::FastRoundedClip(clip) => crate::fast::rounded_clip::record(scene, *clip),
        PaintOperation::Quads(run) => scene.insert_quads(run.clone()),
    }
}

impl Window {
    /// Runs `f`, which paints, and keeps a copy of what it painted in
    /// `record`, replacing what the record held. Only call this during the
    /// paint phase.
    pub fn record_paint<R>(
        &mut self,
        record: &mut PaintRecord,
        f: impl FnOnce(&mut Window) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let start = self.next_frame.scene.paint_operations.len();
        let result = f(self);
        record.operations.clear();
        if let Some(painted) = self.next_frame.scene.paint_operations.get(start..) {
            record.operations.extend(painted.iter().map(copy));
        }
        record.stamp = Some(stamp(self));
        record.region = None;
        result
    }

    /// Runs `f`, which paints, under the content mask `region` in place of
    /// the current one (it may reach past it, as far as the element may later
    /// be moved), and keeps a copy of what it painted. Replays of the record
    /// clip it to the mask current then, and [`Window::replay_paint_at`] may
    /// move it. Only call this during the paint phase.
    pub fn record_paint_in<R>(
        &mut self,
        record: &mut PaintRecord,
        region: Bounds<Pixels>,
        f: impl FnOnce(&mut Window) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        self.content_mask_stack.push(ContentMask { bounds: region });
        let result = self.record_paint(record, f);
        self.content_mask_stack.pop();
        record.region = Some(region);
        result
    }

    /// Paints what a record made with [`Window::record_paint_in`] holds,
    /// moved by `offset`, clipped to the current content mask. Allocates
    /// nothing once the record's paths have been moved twice: primitives are
    /// copied and moved; paths' vertices are moved in place in a copy kept
    /// for it.
    ///
    /// Returns `false`, painting nothing, when the record wasn't made with
    /// `record_paint_in`, the scale factor or opacity changed, it holds rounded
    /// clips, or `offset` isn't a whole number of device pixels (painting
    /// afresh would round positions differently). The caller then paints
    /// afresh. Only call this during the paint phase.
    pub fn replay_paint_at(&mut self, record: &mut PaintRecord, offset: Point<Pixels>) -> bool {
        self.invalidator.debug_assert_paint();
        let (Some(stamp_then), Some(_)) = (record.stamp, record.region) else {
            return false;
        };
        let now = stamp(self);
        if stamp_then.scale_factor != now.scale_factor || stamp_then.opacity != now.opacity {
            return false;
        }
        let delta = offset.scale(now.scale_factor);
        let whole = |v: f32| (v - v.round()).abs() < 1e-3;
        if !whole(delta.x.0) || !whole(delta.y.0) {
            return false;
        }
        let delta = Point {
            x: ScaledPixels(delta.x.0.round()),
            y: ScaledPixels(delta.y.0.round()),
        };
        if record
            .operations
            .iter()
            .any(|op| matches!(op, PaintOperation::FastRoundedClip(_)))
        {
            return false;
        }
        let mask = now.content_mask.scale(now.scale_factor).bounds;
        let turn = record.turn;
        record.turn ^= 1;
        let PaintRecord {
            operations,
            moved_paths,
            moved_quads,
            ..
        } = record;
        let moved = &mut moved_paths[turn];
        let moved_quads = &mut moved_quads[turn];
        let mut batches = 0;
        let scene = &mut self.next_frame.scene;
        let mut paths = 0;
        for operation in operations.iter() {
            match operation {
                PaintOperation::Primitive(Primitive::Path(base)) => {
                    if moved.len() <= paths {
                        moved.push(base.clone());
                    }
                    let Some(path) = moved.get_mut(paths) else {
                        continue;
                    };
                    paths += 1;
                    if path.vertices.len() != base.vertices.len() {
                        *path = base.clone();
                    }
                    // Unique once the scene that held this copy is gone:
                    // moved in place. Shared with `base` only the first time.
                    for (vertex, from) in path.vertices.iter_mut().zip(base.vertices.iter()) {
                        vertex.xy_position = from.xy_position + delta;
                    }
                    path.bounds = moved_bounds(base.bounds, delta);
                    path.content_mask.bounds =
                        moved_bounds(base.content_mask.bounds, delta).intersect(&mask);
                    path.color = base.color;
                    scene.insert_primitive(Primitive::Path(path.clone()));
                }
                PaintOperation::Primitive(primitive) => {
                    let mut primitive = primitive.clone();
                    crate::fast::layers::scene::move_primitive(&mut primitive, delta);
                    clip(&mut primitive, &mask);
                    scene.insert_primitive(primitive);
                }
                PaintOperation::StartLayer(bounds) => {
                    scene.push_layer(moved_bounds(*bounds, delta).intersect(&mask))
                }
                PaintOperation::EndLayer => scene.pop_layer(),
                PaintOperation::FastRoundedClip(_) => {}
                PaintOperation::Quads(run) => {
                    if moved_quads.len() <= batches {
                        moved_quads.push(Default::default());
                    }
                    if let Some(buffer) = moved_quads.get_mut(batches) {
                        batches += 1;
                        scene.insert_quads(run.moved_into(buffer, delta, &mask));
                    }
                }
            }
        }
        moved.truncate(paths);
        moved_quads.truncate(batches);
        true
    }

    /// Paints what `record` holds again, as it was painted. Returns `false`,
    /// painting nothing, when the record was never painted or was painted
    /// under another scale factor, content mask or element opacity than the
    /// current one: the caller then paints afresh, with
    /// [`Window::record_paint`]. Only call this during the paint phase.
    pub fn replay_paint(&mut self, record: &PaintRecord) -> bool {
        self.invalidator.debug_assert_paint();
        let now = stamp(self);
        let Some(then) = record.stamp else {
            return false;
        };
        let scene = &mut self.next_frame.scene;
        if record.region.is_some() {
            if then.scale_factor != now.scale_factor || then.opacity != now.opacity {
                return false;
            }
            let mask = now.content_mask.scale(now.scale_factor).bounds;
            for operation in &record.operations {
                match operation {
                    PaintOperation::Primitive(primitive) => {
                        let mut primitive = primitive.clone();
                        clip(&mut primitive, &mask);
                        scene.insert_primitive(primitive);
                    }
                    PaintOperation::StartLayer(bounds) => scene.push_layer(bounds.intersect(&mask)),
                    PaintOperation::Quads(run) => scene.insert_quads(run.clipped(&mask)),
                    other => insert(scene, other),
                }
            }
            return true;
        }
        if then != now {
            return false;
        }
        for operation in &record.operations {
            insert(scene, operation);
        }
        true
    }
}

impl Window {
    /// Paints `path` moved by `offset`, as `paint_path(path.translated(offset))` would,
    /// copying its vertices once rather than twice. Only call this during the paint phase.
    pub fn paint_path_at(
        &mut self,
        path: &Path<Pixels>,
        offset: Point<Pixels>,
        color: impl Into<crate::Background>,
    ) {
        self.invalidator.debug_assert_paint();
        let scale_factor = self.scale_factor();
        let mut scaled = path.scale(scale_factor);
        let shift = offset.scale(scale_factor);
        for vertex in &mut scaled.vertices {
            vertex.xy_position = vertex.xy_position + shift;
        }
        scaled.bounds.origin = scaled.bounds.origin + shift;
        scaled.content_mask = self.content_mask().scale(scale_factor);
        let color: crate::Background = color.into();
        scaled.color = color.opacity(self.element_opacity());
        self.next_frame
            .scene
            .insert_primitive(crate::fast::layers::paint::snap_path(scaled));
    }
}

impl Path<Pixels> {
    /// This path moved by `offset`, without tessellating it again (only its
    /// vertices are moved), to be painted rather than extended: build a shape once (with
    /// [`PathBuilder::build`](crate::PathBuilder::build)) and paint it
    /// anywhere with [`Window::paint_path`].
    pub fn translated(&self, offset: Point<Pixels>) -> Path<Pixels> {
        let mut path = self.clone();
        let vertices: Vec<_> = path
            .vertices
            .iter()
            .map(|vertex| {
                let mut vertex = vertex.clone();
                vertex.xy_position = vertex.xy_position + offset;
                vertex
            })
            .collect();
        path.vertices = vertices.into();
        path.bounds.origin = path.bounds.origin + offset;
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Bounds, Context, IntoElement, PathBuilder, Render, ScaledPixels, TestAppContext, canvas,
        div, fill, point, prelude::*, px, size,
    };
    use std::{cell::RefCell, rc::Rc};

    struct Painter {
        record: Rc<RefCell<PaintRecord>>,
        replay: Rc<RefCell<bool>>,
        painted_fresh: Rc<RefCell<usize>>,
    }

    impl Render for Painter {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let record = self.record.clone();
            let replay = *self.replay.borrow();
            let fresh = self.painted_fresh.clone();
            div().size_full().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let mut record = record.borrow_mut();
                        if replay && window.replay_paint(&record) {
                            return;
                        }
                        *fresh.borrow_mut() += 1;
                        window.record_paint(&mut record, |window| {
                            for i in 0..3 {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        bounds.origin + point(px(i as f32 * 10.0), px(0.)),
                                        size(px(5.), px(5.)),
                                    ),
                                    crate::red(),
                                ));
                            }
                        });
                    },
                )
                .size_full(),
            )
        }
    }

    #[crate::test]
    fn a_record_replays_what_it_painted(cx: &mut TestAppContext) {
        let record = Rc::new(RefCell::new(PaintRecord::new()));
        let replay = Rc::new(RefCell::new(false));
        let fresh = Rc::new(RefCell::new(0));
        let (view, cx) = cx.add_window_view(|_, _| Painter {
            record: record.clone(),
            replay: replay.clone(),
            painted_fresh: fresh.clone(),
        });
        cx.run_until_parked();
        assert_eq!(*fresh.borrow(), 1);
        assert_eq!(record.borrow().len(), 3);
        assert!(record.borrow().is_recorded());
        let quads = cx.update(|window, _| window.rendered_frame.scene.quads.clone());

        *replay.borrow_mut() = true;
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(*fresh.borrow(), 1, "the second frame replayed the record");
        let replayed = cx.update(|window, _| window.rendered_frame.scene.quads.clone());
        assert_eq!(replayed.len(), quads.len());
        for (a, b) in quads.iter().zip(&replayed) {
            assert_eq!(a.bounds, b.bounds);
            assert_eq!(a.background, b.background);
        }

        record.borrow_mut().clear();
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(*fresh.borrow(), 2, "a cleared record is refused");
    }

    #[test]
    fn a_translated_path_is_the_path_built_there() {
        let shape = |at: Point<Pixels>| {
            let mut builder = PathBuilder::fill();
            builder.move_to(at);
            builder.line_to(at + point(px(10.), px(0.)));
            builder.line_to(at + point(px(10.), px(8.)));
            builder.close();
            builder.build()
        };
        let (Ok(here), Ok(there)) = (shape(point(px(1.), px(2.))), shape(point(px(31.), px(42.))))
        else {
            panic!("paths build");
        };
        let moved = here.translated(point(px(30.), px(40.)));
        assert_eq!(moved.bounds, there.bounds);
        let positions = |path: &Path<Pixels>| -> Vec<_> {
            path.vertices.iter().map(|v| v.xy_position).collect()
        };
        assert_eq!(positions(&moved), positions(&there));
    }

    struct Mover {
        record: Rc<RefCell<PaintRecord>>,
        /// `None`: paint afresh at the offset; `Some`: record at zero once, then move.
        moved: Option<Rc<RefCell<bool>>>,
        offset: Point<Pixels>,
    }

    impl Render for Mover {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let record = self.record.clone();
            let moved = self.moved.clone();
            let offset = self.offset;
            div().size_full().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let paint = |window: &mut Window, at: Point<Pixels>| {
                            for i in 0..3 {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        bounds.origin + at + point(px(i as f32 * 30.0), px(0.)),
                                        size(px(20.), px(20.)),
                                    ),
                                    crate::red(),
                                ));
                            }
                            let mut builder = PathBuilder::fill();
                            let o = bounds.origin + at;
                            builder.move_to(o + point(px(0.), px(30.)));
                            builder.line_to(o + point(px(20.), px(30.)));
                            builder.line_to(o + point(px(10.), px(45.)));
                            builder.close();
                            if let Ok(path) = builder.build() {
                                window.paint_path(path, crate::blue());
                            }
                        };
                        window.with_content_mask(
                            Some(ContentMask {
                                bounds: Bounds::new(bounds.origin, size(px(70.), px(60.))),
                            }),
                            |window| match &moved {
                                None => paint(window, offset),
                                Some(done) => {
                                    let mut record = record.borrow_mut();
                                    if *done.borrow() {
                                        assert!(window.replay_paint_at(&mut record, offset));
                                    } else {
                                        let region = bounds.dilate(px(100.));
                                        window.record_paint_in(&mut record, region, |window| {
                                            paint(window, Point::default())
                                        });
                                        *done.borrow_mut() = true;
                                    }
                                }
                            },
                        );
                    },
                )
                .size_full(),
            )
        }
    }

    fn primitives(window: &Window) -> Vec<(Bounds<ScaledPixels>, Bounds<ScaledPixels>)> {
        let scene = &window.rendered_frame.scene;
        let mut all: Vec<_> = scene
            .quads
            .iter()
            .map(|q| (q.bounds, q.content_mask.bounds))
            .chain(
                scene
                    .paths
                    .iter()
                    .map(|p| (p.bounds, p.content_mask.bounds)),
            )
            .collect();
        all.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        all
    }

    #[crate::test]
    fn a_moved_record_is_what_painting_there_paints(cx: &mut TestAppContext) {
        let offset = point(px(17.), px(-4.));
        let (_, fresh_cx) = cx.add_window_view(|_, _| Mover {
            record: Rc::default(),
            moved: None,
            offset,
        });
        fresh_cx.run_until_parked();
        let fresh = fresh_cx.update(|window, _| primitives(window));

        let done = Rc::new(RefCell::new(false));
        let (view, cx) = cx.add_window_view(|_, _| Mover {
            record: Rc::default(),
            moved: Some(done.clone()),
            offset,
        });
        cx.run_until_parked();
        assert!(*done.borrow());
        // Moved twice more, so both kept path copies are moved in place.
        for _ in 0..2 {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        let moved = cx.update(|window, _| primitives(window));
        assert_eq!(moved, fresh);
    }

    #[crate::test]
    fn a_move_by_part_of_a_device_pixel_is_refused(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| crate::EmptyView);
        cx.update(|window, cx| {
            window
                .invalidator
                .set_phase(crate::window::DrawPhase::Paint);
            let mut record = PaintRecord::new();
            window.record_paint_in(&mut record, Bounds::default(), |_| {});
            assert!(!window.replay_paint_at(&mut record, point(px(0.3), px(0.))));
            assert!(window.replay_paint_at(&mut record, point(px(2.), px(0.))));
            let _ = cx;
            window.invalidator.set_phase(crate::window::DrawPhase::None);
        });
    }
}
