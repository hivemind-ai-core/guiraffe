//! [`PaintContext`]: what every custom painter draws with.
//!
//! A painter (a live layer, a canvas, a clip, lane, key or row painter, a
//! [`FillPaint`](crate::FillPaint)) is given one `PaintContext`. It draws quads, paths, text,
//! images and layers into the window's frame, knows the bounds it paints and the theme, and
//! reads the app and its entities. It cannot change them: there is no way to notify a view,
//! update an entity, move focus or open a window from a painter, so painting never causes
//! more painting. GUIraffe relies on that to replay, move and batch what painters drew.
//!
//! The drawing methods have the names GPUI's `Window` gives them.
//!
//! ```
//! use guiraffe_core::paint::PaintContext;
//! use guiraffe_gpui::{Bounds, Hsla, fill, point, px, size};
//!
//! fn playhead(x: f32, p: &mut PaintContext<'_>) {
//!     let b = p.bounds();
//!     let color: Hsla = p.theme().surfaces().text.to_hsla();
//!     p.paint_quad(fill(
//!         Bounds::new(b.origin + point(px(x), px(0.)), size(px(1.), b.size.height)),
//!         color,
//!     ));
//! }
//! ```
//!
//! An element of your own calls such a painter from its `paint` with
//! [`PaintContext::new`].

use crate::GuiraffeTheme;
use guiraffe_gpui::{
    App, Background, Bounds, BoxShadow, ContentMask, Corners, DynamicTexture, Hsla, PaintQuad,
    PaintRecord, Path, Pixels, Point, QuadBatch, QuadBatchBuilder, QuarterTurn, RenderImage,
    ShapedLine, SharedString, StrikethroughStyle, TextAlign, TextRun, TextStyle,
    TransformationMatrix, UnderlineStyle, Window, WindowTextSystem,
};
use std::{rc::Rc, sync::Arc, time::Instant};

/// Draws into the current frame, and only draws. See the [module docs](self).
pub struct PaintContext<'a> {
    bounds: Bounds<Pixels>,
    window: &'a mut Window,
    app: &'a App,
    /// The theme to draw with, where it is not the current one.
    theme: Option<&'a GuiraffeTheme>,
}

impl<'a> PaintContext<'a> {
    /// A context painting into `bounds` (window coordinates). Only during an element's paint.
    #[inline]
    pub fn new(bounds: Bounds<Pixels>, window: &'a mut Window, app: &'a App) -> Self {
        Self {
            bounds,
            window,
            app,
            theme: None,
        }
    }

    /// A context on the same frame painting into `bounds`, for a part of the area:
    /// `painter.paint(&mut p.at(cell))`. It does not clip.
    #[inline]
    pub fn at(&mut self, bounds: Bounds<Pixels>) -> PaintContext<'_> {
        PaintContext {
            bounds,
            window: self.window,
            app: self.app,
            theme: self.theme,
        }
    }

    /// A context on the same frame whose [`PaintContext::theme`] is `theme`.
    #[inline]
    pub fn themed<'b>(&'b mut self, theme: &'b GuiraffeTheme) -> PaintContext<'b> {
        PaintContext {
            bounds: self.bounds,
            window: self.window,
            app: self.app,
            theme: Some(theme),
        }
    }

    // --- What it knows ---

    /// The area to paint, in window coordinates.
    #[inline]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// The app, to read globals and entities (`entity.read(p.app())`). What it returns does
    /// not borrow the context, so it can be held while drawing.
    #[inline]
    pub fn app(&self) -> &'a App {
        self.app
    }

    /// The current theme. It does not borrow the context.
    #[inline]
    pub fn theme(&self) -> &'a GuiraffeTheme {
        self.theme
            .unwrap_or_else(|| GuiraffeTheme::global(self.app))
    }

    /// Device pixels per logical pixel.
    #[inline]
    pub fn scale_factor(&self) -> f32 {
        self.window.scale_factor()
    }

    pub fn rem_size(&self) -> Pixels {
        self.window.rem_size()
    }

    /// The text style inherited where this paints.
    pub fn text_style(&self) -> TextStyle {
        self.window.text_style()
    }

    /// The inherited text style's line height.
    pub fn line_height(&self) -> Pixels {
        let style = self.window.text_style();
        let rem = self.window.rem_size();
        self.window
            .pixel_snap(style.line_height.to_pixels(style.font_size, rem))
    }

    /// `value` on the nearest device pixel, where layout places elements.
    pub fn pixel_snap(&self, value: Pixels) -> Pixels {
        self.window.pixel_snap(value)
    }

    /// Shapes and measures text. See also [`PaintContext::shape_text`].
    pub fn text_system(&self) -> &Rc<WindowTextSystem> {
        self.window.text_system()
    }

    /// What drawing is clipped to, in window coordinates.
    pub fn content_mask(&self) -> ContentMask<Pixels> {
        self.window.content_mask()
    }

    /// Where the pointer is, in window coordinates.
    pub fn mouse_position(&self) -> Point<Pixels> {
        self.window.mouse_position()
    }

    /// The frame's time, from the app's clock (which tests control).
    pub fn now(&self) -> Instant {
        self.app.background_executor().now()
    }

    /// Whether the user asked for less motion.
    pub fn reduce_motion(&self) -> bool {
        self.app.reduce_motion()
    }

    // --- Drawing ---

    /// A rectangle: [`fill`](guiraffe_gpui::fill), [`outline`](guiraffe_gpui::outline) or
    /// [`quad`](guiraffe_gpui::quad).
    #[inline]
    pub fn paint_quad(&mut self, quad: PaintQuad) {
        self.window.paint_quad(quad);
    }

    /// Builds `batch` from the rectangles `build` pushes, for an element at `origin`.
    pub fn build_quad_batch(
        &mut self,
        batch: &mut QuadBatch,
        origin: Point<Pixels>,
        build: impl FnOnce(&mut QuadBatchBuilder<'_>),
    ) {
        self.window.build_quad_batch(batch, origin, build);
    }

    /// Paints a built batch at `origin`. Returns `false`, painting nothing, when it has to be
    /// built again (never built, or built under another scale, clip or opacity).
    pub fn paint_quad_batch(&mut self, batch: &mut QuadBatch, origin: Point<Pixels>) -> bool {
        self.window.paint_quad_batch(batch, origin)
    }

    /// A tessellated path, from a [`PathBuilder`](guiraffe_gpui::PathBuilder).
    #[inline]
    pub fn paint_path(&mut self, path: Path<Pixels>, color: impl Into<Background>) {
        self.window.paint_path(path, color);
    }

    /// `path` moved by `offset`, without tessellating it again.
    pub fn paint_path_at(
        &mut self,
        path: &Path<Pixels>,
        offset: Point<Pixels>,
        color: impl Into<Background>,
    ) {
        self.window.paint_path_at(path, offset, color);
    }

    pub fn paint_drop_shadows(
        &mut self,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        shadows: &[BoxShadow],
    ) {
        self.window.paint_drop_shadows(bounds, corners, shadows);
    }

    pub fn paint_inset_shadows(
        &mut self,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        shadows: &[BoxShadow],
    ) {
        self.window.paint_inset_shadows(bounds, corners, shadows);
    }

    pub fn paint_underline(
        &mut self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &UnderlineStyle,
    ) {
        self.window.paint_underline(origin, width, style);
    }

    pub fn paint_strikethrough(
        &mut self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &StrikethroughStyle,
    ) {
        self.window.paint_strikethrough(origin, width, style);
    }

    /// One line of `text` in the inherited font, at `size` in `color`. Shaped lines are kept
    /// from frame to frame, so shaping unchanged text again is cheap.
    pub fn shape_text(
        &self,
        text: impl Into<SharedString>,
        size: Pixels,
        color: impl Into<Hsla>,
    ) -> ShapedLine {
        let text = text.into();
        let run = TextRun {
            len: text.len(),
            font: self.window.text_style().font(),
            color: color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.window
            .text_system()
            .shape_line(text, size, &[run], None)
    }

    /// A shaped line, its top left at `origin`, centred vertically in `line_height`.
    pub fn paint_line(&mut self, line: &ShapedLine, origin: Point<Pixels>, line_height: Pixels) {
        self.paint_line_aligned(line, origin, line_height, TextAlign::Left, None);
    }

    /// [`PaintContext::paint_line`], aligned within `width`.
    pub fn paint_line_aligned(
        &mut self,
        line: &ShapedLine,
        origin: Point<Pixels>,
        line_height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
    ) {
        if let Err(error) = line.paint(origin, line_height, align, width, self.window, self.app) {
            tracing::warn!("text was not painted: {error}");
        }
    }

    /// `text` at `origin` in the inherited font and line height: [`PaintContext::shape_text`]
    /// and [`PaintContext::paint_line`] in one.
    pub fn paint_text(
        &mut self,
        text: impl Into<SharedString>,
        origin: Point<Pixels>,
        size: Pixels,
        color: impl Into<Hsla>,
    ) {
        let line = self.shape_text(text, size, color);
        let line_height = self.line_height();
        self.paint_line(&line, origin, line_height);
    }

    /// Frame `frame` of `image`, scaled to `image_bounds` and cropped to `bounds`.
    pub fn paint_image(
        &mut self,
        bounds: Bounds<Pixels>,
        image_bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        image: Arc<RenderImage>,
        frame: usize,
        grayscale: bool,
    ) -> anyhow::Result<()> {
        self.window
            .paint_image(bounds, image_bounds, corners, image, frame, grayscale)
    }

    /// The SVG at asset `path` (or in `data`), in `color`.
    pub fn paint_svg(
        &mut self,
        bounds: Bounds<Pixels>,
        path: SharedString,
        data: Option<&[u8]>,
        transformation: TransformationMatrix,
        color: Hsla,
    ) -> anyhow::Result<()> {
        self.window
            .paint_svg(bounds, path, data, transformation, color, self.app)
    }

    pub fn paint_dynamic_texture(
        &mut self,
        bounds: Bounds<Pixels>,
        texture: DynamicTexture,
    ) -> anyhow::Result<()> {
        self.window.paint_dynamic_texture(bounds, texture)
    }

    // --- Scopes ---

    /// Draws `f` in one layer: over everything painted before it within `layer`, and moved
    /// over it cheaply from frame to frame.
    ///
    /// Inside one layer things are drawn by kind, not by call order: shadows, then quads, then
    /// paths, then text and images. A live layer and a `PaintView` are each one layer, so to
    /// draw a quad over a path there, give the quad a layer of its own.
    pub fn paint_layer<R>(
        &mut self,
        layer: Bounds<Pixels>,
        f: impl FnOnce(&mut PaintContext<'_>) -> R,
    ) -> R {
        let (bounds, app, theme) = (self.bounds, self.app, self.theme);
        self.window.paint_layer(layer, |window| {
            f(&mut PaintContext {
                bounds,
                window,
                app,
                theme,
            })
        })
    }

    /// Draws `f` clipped to `mask` (and to what already clips).
    pub fn with_content_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        f: impl FnOnce(&mut PaintContext<'_>) -> R,
    ) -> R {
        let (bounds, app, theme) = (self.bounds, self.app, self.theme);
        self.window.with_content_mask(mask, |window| {
            f(&mut PaintContext {
                bounds,
                window,
                app,
                theme,
            })
        })
    }

    /// Draws text turned by a quarter: in `f`, [`PaintContext::bounds`] is the upright area to
    /// lay it out in.
    pub fn with_quarter_turn<R>(
        &mut self,
        turn: QuarterTurn,
        turned: Bounds<Pixels>,
        f: impl FnOnce(&mut PaintContext<'_>) -> R,
    ) -> R {
        let (app, theme) = (self.app, self.theme);
        self.window
            .with_quarter_turn(turn, turned, |window, bounds| {
                f(&mut PaintContext {
                    bounds,
                    window,
                    app,
                    theme,
                })
            })
    }

    // --- Keeping paint between frames ---

    /// Draws `f` and keeps what it drew in `record`, for [`PaintContext::replay_paint`].
    pub fn record_paint<R>(
        &mut self,
        record: &mut PaintRecord,
        f: impl FnOnce(&mut PaintContext<'_>) -> R,
    ) -> R {
        let (bounds, app, theme) = (self.bounds, self.app, self.theme);
        self.window.record_paint(record, |window| {
            f(&mut PaintContext {
                bounds,
                window,
                app,
                theme,
            })
        })
    }

    /// [`PaintContext::record_paint`] clipped to `region` instead of what clips now, so
    /// [`PaintContext::replay_paint_at`] can move it into view.
    pub fn record_paint_in<R>(
        &mut self,
        record: &mut PaintRecord,
        region: Bounds<Pixels>,
        f: impl FnOnce(&mut PaintContext<'_>) -> R,
    ) -> R {
        let (bounds, app, theme) = (self.bounds, self.app, self.theme);
        self.window.record_paint_in(record, region, |window| {
            f(&mut PaintContext {
                bounds,
                window,
                app,
                theme,
            })
        })
    }

    /// Draws `record` again. Returns `false`, painting nothing, when it has to be recorded
    /// again (never recorded, or under another scale, clip or opacity).
    pub fn replay_paint(&mut self, record: &PaintRecord) -> bool {
        self.window.replay_paint(record)
    }

    /// Draws `record` moved by `offset`, whole device pixels only (else `false`).
    pub fn replay_paint_at(&mut self, record: &mut PaintRecord, offset: Point<Pixels>) -> bool {
        self.window.replay_paint_at(record, offset)
    }

    /// GUIraffe's own: run `f` before the next frame, from a view that keeps moving or a
    /// cache that paints ahead a little each frame.
    #[doc(hidden)]
    pub fn before_next_frame(&self, f: impl FnOnce(&mut App) + 'static) {
        self.window.on_next_frame(move |_, cx| f(cx));
    }
}
