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
    ContentMask, Path, Pixels, Point, Window,
    scene::{PaintOperation, Scene},
};

/// What a closure painted, to be painted again unchanged. See the
/// [module docs](self) and [`Window::record_paint`].
#[derive(Default)]
pub struct PaintRecord {
    operations: Vec<PaintOperation>,
    stamp: Option<Stamp>,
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
    }
}

fn stamp(window: &Window) -> Stamp {
    Stamp {
        scale_factor: window.scale_factor(),
        content_mask: window.content_mask(),
        opacity: window.element_opacity(),
    }
}

fn copy(operation: &PaintOperation) -> PaintOperation {
    match operation {
        PaintOperation::Primitive(primitive) => PaintOperation::Primitive(primitive.clone()),
        PaintOperation::StartLayer(bounds) => PaintOperation::StartLayer(*bounds),
        PaintOperation::EndLayer => PaintOperation::EndLayer,
        PaintOperation::FastRoundedClip(clip) => PaintOperation::FastRoundedClip(*clip),
    }
}

impl Clone for PaintRecord {
    fn clone(&self) -> Self {
        PaintRecord {
            operations: self.operations.iter().map(copy).collect(),
            stamp: self.stamp,
        }
    }
}

fn insert(scene: &mut Scene, operation: &PaintOperation) {
    match operation {
        PaintOperation::Primitive(primitive) => scene.insert_primitive(primitive.clone()),
        PaintOperation::StartLayer(bounds) => scene.push_layer(*bounds),
        PaintOperation::EndLayer => scene.pop_layer(),
        PaintOperation::FastRoundedClip(clip) => crate::fast::rounded_clip::record(scene, *clip),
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
        result
    }

    /// Paints what `record` holds again, as it was painted. Returns `false`,
    /// painting nothing, when the record was never painted or was painted
    /// under another scale factor, content mask or element opacity than the
    /// current one: the caller then paints afresh, with
    /// [`Window::record_paint`]. Only call this during the paint phase.
    pub fn replay_paint(&mut self, record: &PaintRecord) -> bool {
        self.invalidator.debug_assert_paint();
        if record.stamp != Some(stamp(self)) {
            return false;
        }
        let scene = &mut self.next_frame.scene;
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
        Bounds, Context, IntoElement, PathBuilder, Render, TestAppContext, canvas, div, fill,
        point, prelude::*, px, size,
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
        let (Ok(here), Ok(there)) = (
            shape(point(px(1.), px(2.))),
            shape(point(px(31.), px(42.))),
        ) else {
            panic!("paths build");
        };
        let moved = here.translated(point(px(30.), px(40.)));
        assert_eq!(moved.bounds, there.bounds);
        let positions = |path: &Path<Pixels>| -> Vec<_> {
            path.vertices.iter().map(|v| v.xy_position).collect()
        };
        assert_eq!(positions(&moved), positions(&there));
    }
}
