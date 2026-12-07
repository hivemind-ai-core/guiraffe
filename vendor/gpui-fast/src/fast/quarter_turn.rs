// Modified by Longbridge for gpui-fast.
//! Text painted a quarter turn: [`Window::with_quarter_turn`].
//!
//! Text is laid out and painted as usual, in an *unturned* box: the turned
//! box with its width and height swapped, at the same origin. Every glyph
//! sprite painted inside the scope carries one matrix that turns that box onto
//! the turned one. A quarter turn maps whole device pixels onto whole device
//! pixels, so with the translation rounded to a whole pixel the glyphs stay as
//! crisp as upright ones. The GPU applies the matrix to the sprite's quad and
//! clips the turned quad against the content mask in window space, so the
//! content mask the sprites carry is the window's real one.
//!
//! What the line painter decides in its own coordinates (which glyphs may
//! reach the mask, the bounds of the line's layer) sees the real mask mapped
//! back into the unturned box, and maps its layer back out. Quarter turns map
//! rectangles onto rectangles, so both are exact.
//!
//! Only glyphs turn. Emoji are drawn upright, centred where the turned glyph
//! would be (polychrome sprites carry no matrix). Subpixel antialiasing is
//! off inside the scope: its colour fringes follow the pixel grid, not the
//! glyph. Quads, underlines and other primitives painted inside the scope are
//! not turned; paint only text in it.

use crate::{
    Bounds, ContentMask, Pixels, Point, ScaledPixels, TransformationMatrix, Window, point, size,
};

/// A quarter turn of text, as on a vertical tab or a device strip's title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuarterTurn {
    /// -90°, a quarter turn counterclockwise: the text reads from bottom to
    /// top, the tops of its letters facing left.
    Ccw,
    /// +90°, a quarter turn clockwise: the text reads from top to bottom, the
    /// tops of its letters facing right.
    Cw,
}

impl QuarterTurn {
    /// The turn in degrees, clockwise on screen: -90 or 90.
    pub fn degrees(self) -> f32 {
        match self {
            QuarterTurn::Ccw => -90.,
            QuarterTurn::Cw => 90.,
        }
    }

    /// The unturned box of the turned box `turned`: same origin, width and
    /// height swapped. Text laid out in it along x appears along y.
    pub fn unturned(self, turned: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds {
            origin: turned.origin,
            size: size(turned.size.height, turned.size.width),
        }
    }

    /// Where `p`, a point of the unturned box of `turned`, appears.
    pub fn map_point(self, turned: Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
        let o = turned.origin;
        let (dx, dy) = (p.x - o.x, p.y - o.y);
        match self {
            QuarterTurn::Ccw => point(o.x + dy, o.y + turned.size.height - dx),
            QuarterTurn::Cw => point(o.x + turned.size.width - dy, o.y + dx),
        }
    }

    /// The point of the unturned box of `turned` that appears at `p`.
    pub fn unmap_point(self, turned: Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
        let o = turned.origin;
        let (dx, dy) = (p.x - o.x, p.y - o.y);
        match self {
            QuarterTurn::Ccw => point(o.x + turned.size.height - dy, o.y + dx),
            QuarterTurn::Cw => point(o.x + dy, o.y + turned.size.width - dx),
        }
    }

    /// Where the rectangle `r` of the unturned box of `turned` appears.
    pub fn map_bounds(self, turned: Bounds<Pixels>, r: Bounds<Pixels>) -> Bounds<Pixels> {
        let a = self.map_point(turned, r.origin);
        let b = self.map_point(turned, r.bottom_right());
        Bounds::from_corners(
            point(a.x.min(b.x), a.y.min(b.y)),
            point(a.x.max(b.x), a.y.max(b.y)),
        )
    }

    /// The rectangle of the unturned box of `turned` that appears at `r`.
    pub fn unmap_bounds(self, turned: Bounds<Pixels>, r: Bounds<Pixels>) -> Bounds<Pixels> {
        let a = self.unmap_point(turned, r.origin);
        let b = self.unmap_point(turned, r.bottom_right());
        Bounds::from_corners(
            point(a.x.min(b.x), a.y.min(b.y)),
            point(a.x.max(b.x), a.y.max(b.y)),
        )
    }

    /// The sprite matrix, in device pixels, for [`QuarterTurn::map_point`]
    /// at `scale_factor`, its translation rounded to a whole device pixel.
    pub(crate) fn matrix(self, turned: Bounds<Pixels>, scale_factor: f32) -> TransformationMatrix {
        let o = turned.origin;
        let (rotation_scale, tx, ty) = match self {
            // (x, y) -> (o.x + y - o.y, o.y + h + o.x - x)
            QuarterTurn::Ccw => (
                [[0., 1.], [-1., 0.]],
                o.x.0 - o.y.0,
                o.y.0 + turned.size.height.0 + o.x.0,
            ),
            // (x, y) -> (o.x + w + o.y - y, o.y + x - o.x)
            QuarterTurn::Cw => (
                [[0., -1.], [1., 0.]],
                o.x.0 + turned.size.width.0 + o.y.0,
                o.y.0 - o.x.0,
            ),
        };
        TransformationMatrix {
            rotation_scale,
            translation: [(tx * scale_factor).round(), (ty * scale_factor).round()],
        }
    }
}

/// The turn a window paints glyphs in, while [`Window::with_quarter_turn`]
/// runs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveTurn {
    pub(crate) turn: QuarterTurn,
    pub(crate) turned: Bounds<Pixels>,
    pub(crate) matrix: TransformationMatrix,
}

impl ActiveTurn {
    /// Where the unturned device-pixel rectangle `r` appears, by the matrix.
    pub(crate) fn map_scaled(&self, r: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        let m = &self.matrix;
        let apply = |x: f32, y: f32| {
            (
                m.rotation_scale[0][0] * x + m.rotation_scale[0][1] * y + m.translation[0],
                m.rotation_scale[1][0] * x + m.rotation_scale[1][1] * y + m.translation[1],
            )
        };
        let (x0, y0) = apply(r.origin.x.0, r.origin.y.0);
        let (x1, y1) = apply(
            r.origin.x.0 + r.size.width.0,
            r.origin.y.0 + r.size.height.0,
        );
        Bounds::from_corners(
            point(ScaledPixels(x0.min(x1)), ScaledPixels(y0.min(y1))),
            point(ScaledPixels(x0.max(x1)), ScaledPixels(y0.max(y1))),
        )
    }
}

impl Window {
    /// Paints the text `f` paints a quarter turn, in the turned box `turned`.
    ///
    /// `f` gets the unturned box (the same origin, width and height swapped;
    /// [`QuarterTurn::unturned`]) and paints into it as if upright: shaped
    /// lines along its x axis appear along the turned box's y axis. Inside,
    /// [`Window::content_mask`] is the window's mask mapped into the unturned
    /// box, and a mask pushed inside (in unturned coordinates) clips the
    /// turned glyphs as it would upright ones.
    ///
    /// Only glyphs are turned; emoji stay upright where the turned glyph would
    /// be, and quads, underlines and other primitives are not turned, so
    /// paint only text in it. Subpixel antialiasing is off for the turned
    /// glyphs. Turns don't nest: an inner scope replaces the outer one.
    ///
    /// Costs nothing per glyph beyond the sprite's matrix: the glyphs are
    /// rasterized and cached exactly as upright ones.
    ///
    /// This method should only be called as part of the paint phase of element drawing.
    pub fn with_quarter_turn<R>(
        &mut self,
        turn: QuarterTurn,
        turned: Bounds<Pixels>,
        f: impl FnOnce(&mut Self, Bounds<Pixels>) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let mask = self.content_mask().bounds;
        let active = ActiveTurn {
            turn,
            turned,
            matrix: turn.matrix(turned, self.scale_factor()),
        };
        let outer = self.fast_quarter_turn.replace(active);
        self.content_mask_stack.push(ContentMask {
            bounds: turn.unmap_bounds(turned, mask),
        });
        let result = f(self, turn.unturned(turned));
        self.content_mask_stack.pop();
        self.fast_quarter_turn = outer;
        result
    }

    /// The content mask a glyph sprite carries: the window's snapped mask,
    /// or inside [`Window::with_quarter_turn`], the current mask (in the
    /// unturned box, with any mask pushed inside the scope) mapped back into
    /// the window, since the GPU clips the turned quad there.
    #[inline]
    pub(crate) fn glyph_sprite_mask(&self) -> ContentMask<ScaledPixels> {
        match &self.fast_quarter_turn {
            Some(active) => ContentMask {
                bounds: self.cover_bounds(
                    active
                        .turn
                        .map_bounds(active.turned, self.content_mask().bounds),
                ),
            },
            None => self.snapped_content_mask(),
        }
    }

    /// The matrix a glyph sprite carries.
    #[inline]
    pub(crate) fn glyph_transformation(&self) -> TransformationMatrix {
        match &self.fast_quarter_turn {
            Some(active) => active.matrix,
            None => TransformationMatrix::unit(),
        }
    }

    /// `bounds`, of a layer the current paint pushes, where it appears: inside
    /// a turn, clipped by the current mask in the unturned box (with any mask
    /// pushed inside the scope), then mapped out of it.
    #[inline]
    pub(crate) fn turned_layer_bounds(&self, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.fast_quarter_turn.as_ref().map(|active| {
            let clipped = bounds.intersect(&self.content_mask().bounds);
            if clipped.is_empty() {
                clipped
            } else {
                active.turn.map_bounds(active.turned, clipped)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::px;

    fn turned() -> Bounds<Pixels> {
        Bounds::new(point(px(10.), px(20.)), size(px(16.), px(100.)))
    }

    #[test]
    fn unturned_box_swaps_width_and_height_at_the_same_origin() {
        let u = QuarterTurn::Ccw.unturned(turned());
        assert_eq!(u.origin, turned().origin);
        assert_eq!(u.size, size(px(100.), px(16.)));
    }

    #[test]
    fn ccw_reads_bottom_to_top_with_tops_facing_left() {
        let t = turned();
        let u = QuarterTurn::Ccw.unturned(t);
        // The start of the line's top edge is the turned box's bottom left.
        assert_eq!(
            QuarterTurn::Ccw.map_point(t, u.origin),
            point(px(10.), px(120.))
        );
        // Further along the line is higher up.
        assert_eq!(
            QuarterTurn::Ccw.map_point(t, u.origin + point(px(30.), px(0.))),
            point(px(10.), px(90.))
        );
        // Lower in the line is further right.
        assert_eq!(
            QuarterTurn::Ccw.map_point(t, u.origin + point(px(0.), px(16.))),
            point(px(26.), px(120.))
        );
    }

    #[test]
    fn cw_reads_top_to_bottom_with_tops_facing_right() {
        let t = turned();
        let u = QuarterTurn::Cw.unturned(t);
        assert_eq!(
            QuarterTurn::Cw.map_point(t, u.origin),
            point(px(26.), px(20.))
        );
        assert_eq!(
            QuarterTurn::Cw.map_point(t, u.origin + point(px(30.), px(0.))),
            point(px(26.), px(50.))
        );
        assert_eq!(
            QuarterTurn::Cw.map_point(t, u.origin + point(px(0.), px(16.))),
            point(px(10.), px(20.))
        );
    }

    #[test]
    fn the_unturned_box_maps_onto_the_turned_box_and_back() {
        let t = turned();
        for turn in [QuarterTurn::Ccw, QuarterTurn::Cw] {
            let u = turn.unturned(t);
            assert_eq!(turn.map_bounds(t, u), t);
            assert_eq!(turn.unmap_bounds(t, t), u);
            let r = Bounds::new(point(px(13.), px(22.)), size(px(40.), px(5.)));
            assert_eq!(turn.unmap_bounds(t, turn.map_bounds(t, r)), r);
            let p = point(px(57.5), px(31.25));
            assert_eq!(turn.unmap_point(t, turn.map_point(t, p)), p);
        }
    }

    #[test]
    fn the_matrix_agrees_with_the_mapping_in_device_pixels() {
        let t = turned();
        for scale in [1.0f32, 2.0] {
            for turn in [QuarterTurn::Ccw, QuarterTurn::Cw] {
                let m = turn.matrix(t, scale);
                for p in [
                    point(px(10.), px(20.)),
                    point(px(42.), px(30.)),
                    point(px(110.), px(36.)),
                ] {
                    let got = m.apply(point(px(p.x.0 * scale), px(p.y.0 * scale)));
                    let want = turn.map_point(t, p);
                    assert_eq!(got, point(px(want.x.0 * scale), px(want.y.0 * scale)));
                }
            }
        }
    }

    #[test]
    fn the_translation_is_a_whole_device_pixel() {
        let t = Bounds::new(point(px(10.3), px(20.6)), size(px(16.), px(100.25)));
        for turn in [QuarterTurn::Ccw, QuarterTurn::Cw] {
            let m = turn.matrix(t, 1.5);
            assert_eq!(m.translation[0].fract(), 0.);
            assert_eq!(m.translation[1].fract(), 0.);
        }
    }
}
