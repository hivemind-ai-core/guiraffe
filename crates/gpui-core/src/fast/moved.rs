// Modified by Longbridge for gpui-fast.
//! Cached views drawn again where they moved, without building them.
//!
//! A cached view is drawn from last frame only at the bounds it was drawn at
//! ([`Window::retained_context_matches`]): its primitives and hitboxes are in
//! window coordinates, clipped to the content mask around it. A *movable*
//! cached view ([`ViewElement::movable`](crate::ViewElement::movable)), such
//! as a row of a virtualised list, keeps a second copy of what it drew with
//! only its own clips ([`MovedRecord`]): it is built under an unbounded
//! content mask and what it drew is clipped to the mask around it as it goes
//! into the frame. When it is only moved (same size, same text style and
//! opacity; any content mask), the copy is moved by whole device pixels and
//! clipped to the mask around it now, and nothing is built.
//!
//! What a movable view promises: nothing it drew depends on where it is but
//! through its hitboxes and primitives. Listeners that read a hitbox
//! (`is_hovered`, `contains`) see it moved; a listener closure that captured
//! a position does not, and neither does element state that keeps one. A
//! view drawing what cannot be moved — an input handler, a deferred draw, a
//! rounded clip, a nested retained view, a scroll layer, accessibility nodes
//! — keeps no copy, and is built again when it moves.

use crate::scene::{PaintOperation, Primitive};
use crate::{
    Bounds, ContentMask, Hitbox, Pixels, Point, ScaledPixels, Scene, Window, point, px, size,
};

/// What a movable cached view drew, with its own clips only, at `origin`.
pub(crate) struct MovedRecord {
    /// The view's origin the copy is at.
    pub(crate) origin: Point<Pixels>,
    pub(crate) scale_factor: f32,
    /// Its hitboxes, in order, with their own content masks.
    pub(crate) hitboxes: Vec<Hitbox>,
    /// What it painted, with its own content masks.
    pub(crate) operations: Vec<PaintOperation>,
    /// Whether `operations` holds its paint yet (set at paint).
    pub(crate) painted: bool,
}

impl Clone for MovedRecord {
    fn clone(&self) -> Self {
        Self {
            origin: self.origin,
            scale_factor: self.scale_factor,
            hitboxes: self.hitboxes.clone(),
            operations: self
                .operations
                .iter()
                .map(crate::fast::paint_record::copy)
                .collect(),
            painted: self.painted,
        }
    }
}

/// What a movable view being painted drew, as the scene captures it.
pub(crate) struct Capture {
    pub(crate) operations: Vec<PaintOperation>,
    /// The content mask around the view, which what goes into the frame is
    /// clipped to.
    pub(crate) clip: Bounds<ScaledPixels>,
    /// Something was drawn that cannot be moved.
    pub(crate) tainted: bool,
}

/// A content mask no element reaches past.
pub(crate) fn unbounded() -> ContentMask<Pixels> {
    ContentMask {
        bounds: Bounds::new(point(px(-1.0e7), px(-1.0e7)), size(px(2.0e7), px(2.0e7))),
    }
}

fn mask_of(primitive: &mut Primitive) -> &mut Bounds<ScaledPixels> {
    match primitive {
        Primitive::Shadow(p) => &mut p.content_mask.bounds,
        Primitive::Quad(p) => &mut p.content_mask.bounds,
        Primitive::Path(p) => &mut p.content_mask.bounds,
        Primitive::Underline(p) => &mut p.content_mask.bounds,
        Primitive::MonochromeSprite(p) => &mut p.content_mask.bounds,
        Primitive::SubpixelSprite(p) => &mut p.content_mask.bounds,
        Primitive::PolychromeSprite(p) => &mut p.content_mask.bounds,
        Primitive::Surface(p) => &mut p.content_mask.bounds,
    }
}

/// Clips `primitive` to `clip` as well as its own mask.
pub(crate) fn clip(primitive: &mut Primitive, clip: &Bounds<ScaledPixels>) {
    let mask = mask_of(primitive);
    *mask = mask.intersect(clip);
}

impl Scene {
    /// Starts capturing what is painted, clipping it to `clip` as it goes
    /// in. False, capturing nothing, when a capture is under way (the
    /// outermost movable view captures for the views inside it).
    pub(crate) fn begin_capture(&mut self, clip: Bounds<ScaledPixels>) -> bool {
        if self.capture.is_some() {
            return false;
        }
        self.capture = Some(Box::new(Capture {
            operations: Vec::new(),
            clip,
            tainted: false,
        }));
        true
    }

    pub(crate) fn finish_capture(&mut self) -> Option<Box<Capture>> {
        self.capture.take()
    }

    /// Notes that what is being painted cannot be moved.
    pub(crate) fn taint_capture(&mut self) {
        if let Some(capture) = &mut self.capture {
            capture.tainted = true;
        }
    }
}

/// Whether `delta`, scaled, is a whole number of device pixels: painting
/// afresh there would round positions as the copy has them.
pub(crate) fn whole_device_pixels(
    delta: Point<Pixels>,
    scale_factor: f32,
) -> Option<Point<ScaledPixels>> {
    let d = delta.scale(scale_factor);
    let whole = |v: f32| (v - v.round()).abs() < 1e-3;
    (whole(d.x.0) && whole(d.y.0)).then(|| Point {
        x: ScaledPixels(d.x.0.round()),
        y: ScaledPixels(d.y.0.round()),
    })
}

impl Window {
    /// Paints the copy `moved` holds into the frame, moved by `by` (device
    /// pixels) and clipped to the current content mask.
    pub(crate) fn paint_moved(&mut self, moved: &MovedRecord, by: Point<ScaledPixels>) {
        let mask = self.content_mask().scale(self.scale_factor()).bounds;
        let scene = &mut self.next_frame.scene;
        for operation in &moved.operations {
            match operation {
                PaintOperation::Primitive(primitive) => {
                    let mut primitive = primitive.clone();
                    crate::fast::layers::scene::move_primitive(&mut primitive, by);
                    clip(&mut primitive, &mask);
                    scene.insert_primitive(primitive);
                }
                PaintOperation::StartLayer(bounds) => {
                    let mut bounds = *bounds;
                    bounds.origin = bounds.origin + by;
                    scene.push_layer(bounds.intersect(&mask))
                }
                PaintOperation::EndLayer => scene.pop_layer(),
                PaintOperation::FastRoundedClip(_) => {}
                PaintOperation::Quads(run) => scene.insert_quads(run.moved(by, &mask)),
            }
        }
    }
}

impl Window {
    /// Paints a movable view being built, whose record is `index`, keeping
    /// a copy of what it paints with its own clips. Drops the record's copy
    /// when it painted what cannot be moved.
    pub(crate) fn paint_capturing(&mut self, index: usize, paint: impl FnOnce(&mut Window)) {
        let mask = self.content_mask();
        let clip = mask.scale(self.scale_factor()).bounds;
        let handlers = self.next_frame.input_handlers.len();
        let controls = self.next_frame.window_control_hitboxes.len();
        let began = self.next_frame.scene.begin_capture(clip);
        if began {
            self.content_mask_stack.push(unbounded());
        }
        paint(self);
        let capture = if began {
            self.content_mask_stack.pop();
            self.next_frame.scene.finish_capture()
        } else {
            None
        };
        let clean = handlers == self.next_frame.input_handlers.len()
            && controls == self.next_frame.window_control_hitboxes.len();
        let record = &mut self.next_frame.retained.records[index];
        match (capture, record.moved.as_mut()) {
            (Some(capture), Some(moved)) if clean && !capture.tainted => {
                let moved = std::rc::Rc::make_mut(moved);
                moved.operations = capture.operations;
                moved.painted = true;
            }
            _ => record.moved = None,
        }
    }

    /// Draws last frame's record `previous` of a movable view at `bounds`
    /// from its moved copy, if only its place changed. Returns the record
    /// drawn into this frame.
    pub(crate) fn reuse_moved(
        &mut self,
        previous: usize,
        bounds: Bounds<Pixels>,
        cx: &mut crate::App,
    ) -> Option<usize> {
        let scale_factor = self.scale_factor();
        let record = &self.rendered_frame.retained.records[previous];
        let moved = record.moved.as_ref()?;
        let context = &record.context;
        let hitboxes =
            record.prepaint_range.end.hitboxes_index - record.prepaint_range.start.hitboxes_index;
        if !moved.painted
            || record.nested != 0
            || moved.scale_factor != scale_factor
            || moved.hitboxes.len() != hitboxes
            || context.bounds.size != bounds.size
            || context.opacity.to_bits() != self.element_opacity.to_bits()
            || context.input_inert != self.input_inert
            || context.composition_surface != crate::fast::composition::input_surface(self)
            || context.text_style != self.text_style()
            || crate::fast::layers::paint::inside_layer(self)
            || self.is_a11y_active()
        {
            return None;
        }
        // Moved from where it was drawn last frame, and from where the copy is.
        let delta = bounds.origin - context.bounds.origin;
        let from_copy = bounds.origin - moved.origin;
        let scaled = whole_device_pixels(from_copy, scale_factor)?;
        whole_device_pixels(delta, scale_factor)?;
        let moved = moved.clone();
        let index = self.reuse_retained_prepaint(previous, false, cx);
        let mask = self.content_mask();
        let start = self.next_frame.retained.records[index]
            .prepaint_range
            .start
            .hitboxes_index;
        for (live, own) in self.next_frame.hitboxes[start..]
            .iter_mut()
            .zip(moved.hitboxes.iter())
        {
            live.bounds = own.bounds;
            live.bounds.origin += from_copy;
            let mut own_mask = own.content_mask.bounds;
            own_mask.origin += from_copy;
            live.content_mask.bounds = own_mask.intersect(&mask.bounds);
        }
        let record = &mut self.next_frame.retained.records[index];
        let context = std::rc::Rc::make_mut(&mut record.context);
        context.bounds = bounds;
        context.content_mask = mask;
        record.moved = Some(moved);
        record.moved_by = Some((delta, scaled));
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Context, Entity, IntoElement, Render, StyleRefinement, Styled, TestAppContext,
        VisualTestContext, Window, div, point, prelude::*, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct Row {
        renders: Rc<Cell<usize>>,
        hovered: Rc<Cell<bool>>,
    }

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            let hovered = self.hovered.clone();
            div()
                .id("row")
                .size_full()
                .bg(crate::red())
                .child(div().w(px(10.)).h(px(5.)).bg(crate::blue()))
                .on_mouse_move(move |_, _, _| hovered.set(true))
        }
    }

    /// A clipped list of rows placed at `offset`, rows cached and movable.
    struct List {
        rows: Vec<Entity<Row>>,
        offset: f32,
        movable: bool,
    }

    impl Render for List {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut list = div().relative().w(px(100.)).h(px(50.)).overflow_hidden();
            for (i, row) in self.rows.iter().enumerate() {
                let mut style = StyleRefinement::default()
                    .absolute()
                    .top(px(i as f32 * 20. - self.offset))
                    .left(px(0.))
                    .w(px(100.))
                    .h(px(20.));
                style = style.clone();
                let element = row.clone().cached(style);
                let element = if self.movable {
                    element.movable()
                } else {
                    element
                };
                list = list.child(element);
            }
            list
        }
    }

    fn quads(cx: &mut VisualTestContext) -> String {
        cx.update(|window, _| format!("{:?}", window.painted_quads()))
    }

    fn full_redraw(cx: &mut VisualTestContext) -> String {
        cx.update(|window, cx| {
            window.set_view_retention(false);
            window.refresh();
            window.draw(cx).clear(cx);
            let quads = format!("{:?}", window.painted_quads());
            window.set_view_retention(true);
            window.refresh();
            window.draw(cx).clear(cx);
            quads
        })
    }

    fn mount(
        cx: &mut TestAppContext,
        movable: bool,
    ) -> (
        Entity<List>,
        Vec<Rc<Cell<usize>>>,
        Rc<Cell<bool>>,
        &mut VisualTestContext,
    ) {
        let renders: Vec<_> = (0..4).map(|_| Rc::new(Cell::new(0))).collect();
        let hovered = Rc::new(Cell::new(false));
        let counters = renders.clone();
        let hover = hovered.clone();
        let (list, cx) = cx.add_window_view(move |_, cx| List {
            rows: counters
                .iter()
                .map(|renders| {
                    cx.new(|_| Row {
                        renders: renders.clone(),
                        hovered: hover.clone(),
                    })
                })
                .collect(),
            offset: 0.,
            movable,
        });
        // Off the list: a row that moves under the pointer is hovered
        // differently, and is built again for that.
        cx.simulate_mouse_move(point(px(300.), px(300.)), None, crate::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (list, renders, hovered, cx)
    }

    fn scroll(list: &Entity<List>, offset: f32, cx: &mut VisualTestContext) {
        list.update(cx, |list, cx| {
            list.offset = offset;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[crate::test]
    fn moved_rows_are_drawn_from_their_copies(cx: &mut TestAppContext) {
        let (list, renders, _, cx) = mount(cx, true);
        // Rows 2 and 3 are clipped at the bottom edge, then move into view.
        for offset in [3., 7., 15., 30.] {
            // The full redraw below renders every row: count from here.
            let before: Vec<usize> = renders.iter().map(|r| r.get()).collect();
            scroll(&list, offset, cx);
            let now: Vec<usize> = renders.iter().map(|r| r.get()).collect();
            assert_eq!(now, before, "a row moved at offset {offset} rendered");
            let moved = quads(cx);
            assert_eq!(
                moved,
                full_redraw(cx),
                "offset {offset}: drawn as a full redraw"
            );
        }
    }

    #[crate::test]
    fn unmovable_rows_render_when_they_move(cx: &mut TestAppContext) {
        let (list, renders, _, cx) = mount(cx, false);
        let before = renders[0].get();
        scroll(&list, 3., cx);
        assert_eq!(renders[0].get(), before + 1);
    }

    #[crate::test]
    fn a_moved_rows_hitbox_moves_with_it(cx: &mut TestAppContext) {
        let (list, _, hovered, cx) = mount(cx, true);
        scroll(&list, 15., cx);
        // Row 1 now spans y 5..25: a move at y 6 is inside it.
        cx.simulate_mouse_move(point(px(50.), px(6.)), None, crate::Modifiers::default());
        assert!(hovered.get());
    }

    #[crate::test]
    fn a_sub_pixel_offset_still_draws_as_a_full_redraw(cx: &mut TestAppContext) {
        let (list, _, _, cx) = mount(cx, true);
        let scale = cx.update(|window, _| window.scale_factor());
        for offset in [0.3 / scale, 1.7, 2.2 / scale] {
            scroll(&list, offset, cx);
            let moved = quads(cx);
            assert_eq!(moved, full_redraw(cx), "offset {offset}");
        }
    }
}
