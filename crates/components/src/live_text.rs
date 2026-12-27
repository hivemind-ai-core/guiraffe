//! Live text: a value that changes many times a second (a transport position, a level in dB,
//! a frame counter), written without laying anything out.
//!
//! A [`LiveText`] is a [live layer](guiraffe_layout::LiveLayer) that reads a [`LiveCell`] and
//! paints what a formatter makes of it, in the text style it is placed in. A write repaints
//! the text alone. Its box is the one you give it, so size that for the longest text; use
//! tabular digits or a monospaced font to keep numbers from moving.
//!
//! ```
//! use guiraffe_components::LiveText;
//! use guiraffe_core::live::LiveCell;
//! use guiraffe_gpui::{App, IntoElement, ParentElement, Styled, TextAlign, div, px};
//! use guiraffe_layout::live_layer;
//!
//! fn transport(seconds: &LiveCell<f64>, cx: &mut App) -> impl IntoElement + use<> {
//!     let text = LiveText::new(seconds, |s| format!("{s:.2} s").into()).align(TextAlign::Right);
//!     div().w(px(80.)).h(px(20.)).child(&live_layer(text, cx))
//! }
//! ```
//!
//! It is painted, not read out: name the control it belongs to with `aria_label` and give it
//! its value there when it changes for a reason worth announcing.

use guiraffe_core::PaintContext;
use guiraffe_core::live::{LiveCell, LiveValue};
use guiraffe_gpui::{Pixels, SharedString, TextAlign, point, px};
use guiraffe_layout::{LiveFrame, LiveLayer, Motion, Sources};

/// Text painted from a live value (see the [module docs](self)).
pub struct LiveText<T: LiveValue> {
    cell: LiveCell<T>,
    format: Box<dyn Fn(T) -> SharedString>,
    align: TextAlign,
    /// The cell's version when `text` was written.
    seen: Option<u64>,
    text: SharedString,
}

impl<T: LiveValue> LiveText<T> {
    /// `cell`'s value as `format` writes it. The formatter runs once per change.
    pub fn new(cell: &LiveCell<T>, format: impl Fn(T) -> SharedString + 'static) -> Self {
        Self {
            cell: cell.clone(),
            format: Box::new(format),
            align: TextAlign::Left,
            seen: None,
            text: SharedString::default(),
        }
    }

    /// Where the text sits across its box (left by default). It is centred in its height.
    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// The text last painted.
    pub fn text(&self) -> &SharedString {
        &self.text
    }

    /// Where `width` starts in a box `room` wide.
    fn inset(&self, room: Pixels, width: Pixels) -> Pixels {
        match self.align {
            TextAlign::Left => px(0.),
            TextAlign::Center => (room - width) / 2.,
            TextAlign::Right => room - width,
        }
    }
}

impl<T: LiveValue> LiveLayer for LiveText<T> {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.cell);
    }

    fn paint(&mut self, _: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        let version = self.cell.version();
        if self.seen != Some(version) {
            self.seen = Some(version);
            self.text = (self.format)(self.cell.get());
        }
        let style = p.text_style();
        let size = style.font_size.to_pixels(p.rem_size());
        let line = p.shape_text(self.text.clone(), size, style.color);
        let (b, height) = (p.bounds(), p.line_height());
        // On device pixels, where layout would put a text element.
        let width = line.width.ceil();
        let origin = point(
            p.pixel_snap(b.origin.x + self.inset(b.size.width, width)),
            p.pixel_snap(b.origin.y + (b.size.height - height) / 2.),
        );
        p.paint_line(&line, origin, height);
        Motion::Settled
    }
}
