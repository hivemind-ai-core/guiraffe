//! One line of text turned a quarter turn: [`Text::rotate`](crate::Text::rotate).
//!
//! The element's box is the turned size: as wide as the line is high, and as
//! tall as the line is long. Hit-testing and tooltips of anything wrapping it
//! follow that box. The glyphs are painted by GPUI's
//! [`Window::with_quarter_turn`](gpui_kit::Window::with_quarter_turn), each a
//! sprite with a quarter-turn matrix, so they are rasterized and cached like
//! upright ones.
//!
//! The line is shaped once, when it is laid out, with the inherited text style
//! (the wrapping [`Text`](crate::Text) sets the theme's type tokens). Painting
//! a truncated line only measures where to cut the shaped line: the glyphs
//! before the cut are clipped there and the ellipsis is painted after them, so
//! no string is built.

use gpui_kit::{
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

    fn a11y_role(&self) -> Option<gpui_kit::accesskit::Role> {
        Some(gpui_kit::accesskit::Role::Label)
    }

    /// The accessible name is the string as written, whatever the turn and
    /// however much of it is shown.
    fn write_a11y_info(&self, node: &mut gpui_kit::accesskit::Node) {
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
        let turn = self.turn;
        let TurnedLayout {
            line,
            ellipsis,
            line_height,
        } = layout;
        let line_height = *line_height;
        let unturned = turn.unturned(bounds);
        let room = f32::from(unturned.size.width);
        let ellipsis_width = ellipsis.as_ref().map_or(0., |e| f32::from(e.width));
        // Nothing painted leaves the box.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            match fit(f32::from(line.width), ellipsis_width, room, self.truncate) {
                Fit::Whole => {
                    window.with_quarter_turn(turn, bounds, |window, unturned| {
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
                Fit::Cut { keep } => {
                    let cut = match line.index_for_x(px(keep)) {
                        Some(index) => trim_cut(line.text.as_ref(), index),
                        None => line.len,
                    };
                    let cut_x = line.x_for_index(cut);
                    if cut > 0 {
                        let kept = Bounds::new(unturned.origin, size(cut_x, unturned.size.height));
                        let kept = turn.map_bounds(bounds, kept);
                        window.with_content_mask(Some(ContentMask { bounds: kept }), |window| {
                            window.with_quarter_turn(turn, bounds, |window, unturned| {
                                let _ = line.paint(
                                    unturned.origin,
                                    line_height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            });
                        });
                    }
                    if let Some(ellipsis) = ellipsis {
                        window.with_quarter_turn(turn, bounds, |window, unturned| {
                            let _ = ellipsis.paint(
                                unturned.origin + point(cut_x, px(0.)),
                                line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                }
            }
        });
    }
}

#[cfg(test)]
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
        assert_eq!(text.a11y_role(), Some(gpui_kit::accesskit::Role::Label));
        let mut node = gpui_kit::accesskit::Node::new(gpui_kit::accesskit::Role::Label);
        text.write_a11y_info(&mut node);
        assert_eq!(node.value(), Some("Reverb Pro"));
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
