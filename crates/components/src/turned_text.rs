//! One line of text turned a quarter turn: [`Text::rotate`](crate::Text::rotate).
//!
//! The element's box is the turned size: as wide as the line is high, and as
//! tall as the line is long. Hit-testing and tooltips of anything wrapping it
//! follow that box. The glyphs are painted by GPUI's
//! [`Window::with_quarter_turn`](guiraffe_gpui::Window::with_quarter_turn), each a
//! sprite with a quarter-turn matrix, so they are rasterized and cached like
//! upright ones.
//!
//! The line is shaped once, when it is laid out, with the inherited text style
//! (the wrapping [`Text`](crate::Text) sets the theme's type tokens). Painting
//! a truncated line only measures where to cut the shaped line: the glyphs
//! before the cut are clipped there and the ellipsis is painted after them, so
//! no string is built.

use guiraffe_gpui::{
    App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, QuarterTurn, ShapedLine, SharedString, Style, TextAlign, Window, point, px,
    size,
};

const ELLIPSIS: &str = "…";

/// How a line `natural` long fits in `room`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fit {
    /// The whole line fits, or isn't truncated.
    Whole,
    /// Keep what fits in `keep` and put the ellipsis after it.
    Cut { keep: f32 },
}

/// How a line `natural` long fits in `room` when truncating with an ellipsis
/// `ellipsis` long. A line that fits to within a hundredth of a pixel is
/// whole, so rounding of the laid-out box never cuts it.
pub(crate) fn fit(natural: f32, ellipsis: f32, room: f32, truncate: bool) -> Fit {
    if !truncate || natural <= room + 0.01 {
        Fit::Whole
    } else {
        Fit::Cut {
            keep: (room - ellipsis).max(0.),
        }
    }
}

/// `cut`, a char boundary of `text`, moved back over the whitespace before
/// it, so the ellipsis follows the last word.
pub(crate) fn trim_cut(text: &str, cut: usize) -> usize {
    let cut = cut.min(text.len());
    text.get(..cut)
        .map(|kept| kept.trim_end().len())
        .unwrap_or(cut)
}

/// Where a shaped `line` is cut to fit `room` with an ellipsis
/// `ellipsis_width` long: `None` when it is painted whole, else how many bytes
/// of its text are kept and where along the line the kept glyphs end (and the
/// ellipsis starts).
pub(crate) fn cut_line(
    line: &ShapedLine,
    ellipsis_width: f32,
    room: f32,
    truncate: bool,
) -> Option<(usize, Pixels)> {
    match fit(f32::from(line.width), ellipsis_width, room, truncate) {
        Fit::Whole => None,
        Fit::Cut { keep } => {
            let kept = match line.index_for_x(px(keep)) {
                Some(index) => trim_cut(line.text.as_ref(), index),
                None => line.len,
            };
            Some((kept, line.x_for_index(kept)))
        }
    }
}

/// The turned line element. See the module docs.
pub(crate) struct TurnedText {
    pub(crate) id: ElementId,
    pub(crate) text: SharedString,
    pub(crate) turn: QuarterTurn,
    pub(crate) truncate: bool,
}

/// What laying the line out produced, kept for painting.
pub(crate) struct TurnedLayout {
    line: ShapedLine,
    ellipsis: Option<ShapedLine>,
    line_height: Pixels,
}

impl IntoElement for TurnedText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TurnedText {
    type RequestLayoutState = TurnedLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<guiraffe_gpui::accesskit::Role> {
        Some(guiraffe_gpui::accesskit::Role::Label)
    }

    /// The accessible name is the string as written, whatever the turn and
    /// however much of it is shown.
    fn write_a11y_info(&self, node: &mut guiraffe_gpui::accesskit::Node) {
        node.set_value(self.text.to_string());
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, TurnedLayout) {
        let text_style = window.text_style();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = text_style.line_height_in_pixels(window.rem_size());
        // A label is one line: a newline would make the shaper panic.
        let text = match self.text.find('\n') {
            Some(_) => SharedString::from(self.text.replace('\n', " ")),
            None => self.text.clone(),
        };
        let run = text_style.to_run(text.len());
        let line =
            window
                .text_system()
                .shape_line(text, font_size, std::slice::from_ref(&run), None);
        let ellipsis = self.truncate.then(|| {
            let run = text_style.to_run(ELLIPSIS.len());
            window.text_system().shape_line(
                SharedString::new_static(ELLIPSIS),
                font_size,
                std::slice::from_ref(&run),
                None,
            )
        });
        let length = px(f32::from(line.width).ceil());
        let mut style = Style {
            size: size(line_height.into(), length.into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        if self.truncate {
            // Give way along the turned axis down to nothing; the ellipsis
            // takes over.
            style.flex_shrink = 1.;
            style.min_size.height = px(0.).into();
        }
        (
            window.request_layout(style, [], cx),
            TurnedLayout {
                line,
                ellipsis,
                line_height,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut TurnedLayout,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut TurnedLayout,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let TurnedLayout {
            line,
            ellipsis,
            line_height,
        } = layout;
        let line_height = *line_height;
        let room = f32::from(self.turn.unturned(bounds).size.width);
        let ellipsis_width = ellipsis.as_ref().map_or(0., |e| f32::from(e.width));
        let cut = cut_line(line, ellipsis_width, room, self.truncate);
        // Nothing painted leaves the box.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_quarter_turn(self.turn, bounds, |window, unturned| {
                let Some((kept, cut_x)) = cut else {
                    let _ = line.paint(
                        unturned.origin,
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    return;
                };
                if kept > 0 {
                    // The glyphs before the cut, clipped at it (a mask in the
                    // unturned box).
                    let kept_box = Bounds::new(unturned.origin, size(cut_x, unturned.size.height));
                    window.with_content_mask(Some(ContentMask { bounds: kept_box }), |window| {
                        let _ = line.paint(
                            unturned.origin,
                            line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    });
                }
                if let Some(ellipsis) = ellipsis {
                    let _ = ellipsis.paint(
                        unturned.origin + point(cut_x, px(0.)),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            });
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_fits_is_whole() {
        assert_eq!(fit(80., 8., 100., true), Fit::Whole);
        assert_eq!(fit(100.005, 8., 100., true), Fit::Whole);
    }

    #[test]
    fn a_line_that_is_not_truncated_is_whole_however_long() {
        assert_eq!(fit(300., 8., 100., false), Fit::Whole);
    }

    #[test]
    fn a_long_line_keeps_the_room_less_the_ellipsis() {
        assert_eq!(fit(300., 8., 100., true), Fit::Cut { keep: 92. });
        assert_eq!(fit(300., 8., 5., true), Fit::Cut { keep: 0. });
    }

    #[test]
    fn the_accessible_name_is_the_string_as_written() {
        let text = TurnedText {
            id: ElementId::Integer(1),
            text: "Reverb Pro".into(),
            turn: QuarterTurn::Ccw,
            truncate: true,
        };
        assert_eq!(
            text.a11y_role(),
            Some(guiraffe_gpui::accesskit::Role::Label)
        );
        let mut node = guiraffe_gpui::accesskit::Node::new(guiraffe_gpui::accesskit::Role::Label);
        text.write_a11y_info(&mut node);
        assert_eq!(node.value(), Some("Reverb Pro"));
    }

    /// Shapes `text` and the ellipsis in a test window's text style.
    fn shaped(
        cx: &mut guiraffe_gpui::TestAppContext,
        text: &'static str,
    ) -> (ShapedLine, ShapedLine) {
        let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::EmptyView);
        vcx.update(|window, _| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let shape = |text: &'static str| {
                let run = style.to_run(text.len());
                window.text_system().shape_line(
                    SharedString::new_static(text),
                    font_size,
                    std::slice::from_ref(&run),
                    None,
                )
            };
            (shape(text), shape(ELLIPSIS))
        })
    }

    #[guiraffe_gpui::test]
    fn a_long_line_keeps_whole_words_and_the_ellipsis_starts_at_the_cut(
        cx: &mut guiraffe_gpui::TestAppContext,
    ) {
        let (line, ellipsis) = shaped(cx, "Multiband Compressor");
        let ellipsis_width = f32::from(ellipsis.width);
        assert!(ellipsis_width > 0., "the ellipsis is shaped");
        // A cut inside a word keeps the glyphs that fit, as CSS's ellipsis does.
        let room = f32::from(line.x_for_index("Multiband C".len())) + ellipsis_width + 0.5;
        let (kept, cut_x) = cut_line(&line, ellipsis_width, room, true).unwrap();
        assert_eq!(&line.text[..kept], "Multiband C");
        assert_eq!(cut_x, line.x_for_index(kept));
        assert!(
            f32::from(cut_x) + ellipsis_width <= room,
            "the ellipsis fits"
        );
        // A cut just after a space backs off it: the ellipsis follows the word.
        let room = f32::from(line.x_for_index("Multiband ".len())) + ellipsis_width + 0.5;
        let (kept, cut_x) = cut_line(&line, ellipsis_width, room, true).unwrap();
        assert_eq!(&line.text[..kept], "Multiband");
        assert_eq!(cut_x, line.x_for_index("Multiband".len()));
        // Room for a little less than the first glyph keeps nothing but the ellipsis.
        let (kept, cut_x) = cut_line(&line, ellipsis_width, ellipsis_width + 1., true).unwrap();
        assert_eq!((kept, cut_x), (0, px(0.)));
        // A line that fits is whole; one that isn't truncated is whole.
        let whole = f32::from(line.width) + 1.;
        assert_eq!(cut_line(&line, ellipsis_width, whole, true), None);
        assert_eq!(cut_line(&line, ellipsis_width, 10., false), None);
    }

    #[test]
    fn the_cut_backs_off_trailing_whitespace() {
        assert_eq!(trim_cut("Reverb Pro", 7), 6);
        assert_eq!(trim_cut("Reverb  Pro", 8), 6);
        assert_eq!(trim_cut("Reverb", 3), 3);
        assert_eq!(trim_cut("   x", 2), 0);
        assert_eq!(trim_cut("ab", 9), 2);
    }
}
