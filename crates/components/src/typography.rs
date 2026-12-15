//! Text and Title with the theme's type scale.

use std::hash::{Hash, Hasher};

use guiraffe_core::{ColorName, Size};
use guiraffe_gpui::{
    App, ElementId, FontWeight, IntoElement, ParentElement, QuarterTurn, RenderOnce, SharedString,
    StyleRefinement, Styled, Window, div, px,
};

use crate::style::{hsla, surfaces, theme};

#[derive(IntoElement)]
pub struct Text {
    text: SharedString,
    size: Size,
    color: Option<ColorName>,
    dimmed: bool,
    weight: Option<FontWeight>,
    truncate: bool,
    rotate: Option<QuarterTurn>,
    id: Option<ElementId>,
    style: StyleRefinement,
}

impl Text {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            size: Size::Md,
            color: None,
            dimmed: false,
            weight: None,
            truncate: false,
            rotate: None,
            id: None,
            style: StyleRefinement::default(),
        }
    }
}

crate::props!(Text { size: Size => size, dimmed: bool => dimmed, truncate: bool => truncate });

impl Text {
    pub fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }
    pub fn fw(mut self, w: FontWeight) -> Self {
        self.weight = Some(w);
        self
    }

    /// Turns the text a quarter turn: [`QuarterTurn::Ccw`] (-90°) reads from
    /// bottom to top, as on a device strip's title; [`QuarterTurn::Cw`]
    /// (+90°) from top to bottom.
    ///
    /// The text is one line, and its box is the turned size: as wide as the
    /// line is high and as tall as the line is long, so layout, hit-testing
    /// and tooltips of whatever wraps it follow what is drawn. In a box set
    /// taller than the line, it sits where reading starts: at the bottom for
    /// `Ccw`, at the top for `Cw`.
    /// With [`Text::truncate`] the box can shrink along the turned axis, and
    /// the line ends in an ellipsis where it is cut. Size, color, weight and
    /// dimming come from the same theme tokens as upright text.
    ///
    /// The text is an accessibility label whose value is the string as
    /// written. Its element id comes from where `rotate` was called and the
    /// text; give labels built in a loop their own with [`Text::id`].
    ///
    /// ```ignore
    /// Text::new("Reverb").size(Size::Sm).rotate(QuarterTurn::Ccw).truncate(true).h_full()
    /// ```
    #[track_caller]
    pub fn rotate(mut self, turn: QuarterTurn) -> Self {
        self.rotate = Some(turn);
        if self.id.is_none() {
            let site = std::panic::Location::caller();
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (site.file(), site.line(), site.column(), self.text.as_ref()).hash(&mut hasher);
            self.id = Some(ElementId::Integer(hasher.finish()));
        }
        self
    }

    /// The element id of a turned text's accessibility label (see
    /// [`Text::rotate`]). Upright text has no label of its own and ignores it.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl Styled for Text {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Text {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let s = surfaces(cx);
        let t = theme(cx);
        let color = match (self.color, self.dimmed) {
            (Some(c), _) => {
                t.variant(Some(c), guiraffe_core::Variant::Subtle)
                    .foreground
            }
            (None, true) => s.dimmed,
            (None, false) => s.text,
        };
        let fs = self.size.font_size() * t.scale;
        let mut el = div()
            .text_size(px(fs))
            .line_height(px(fs * self.size.line_height()))
            .text_color(hsla(color));
        if let Some(w) = self.weight {
            el = el.font_weight(w);
        }
        if let Some(turn) = self.rotate {
            // A column, so a truncating line gives way to a box set shorter,
            // with the line where reading starts: the bottom for `Ccw`, the
            // top for `Cw`. The caller's style comes last and can move it.
            let el = el.flex().flex_col().overflow_hidden();
            let el = match turn {
                QuarterTurn::Ccw => el.justify_end(),
                QuarterTurn::Cw => el.justify_start(),
            };
            let el = crate::style::refine(el, &self.style);
            let id = self
                .id
                .unwrap_or_else(|| ElementId::Name(self.text.clone()));
            return el
                .child(crate::turned_text::TurnedText {
                    id,
                    text: self.text,
                    turn,
                    truncate: self.truncate,
                })
                .into_any_element();
        }
        if self.truncate {
            el = el.truncate();
        }
        let el = crate::style::refine(el, &self.style);
        el.child(self.text).into_any_element()
    }
}

/// Heading `order` 1..=6 (clamped), sized like Mantine's h1–h6.
#[derive(IntoElement)]
pub struct Title {
    text: SharedString,
    order: u8,
    style: StyleRefinement,
}

impl Title {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            order: 1,
            style: StyleRefinement::default(),
        }
    }
    pub fn order(mut self, order: u8) -> Self {
        self.order = order.clamp(1, 6);
        self
    }
}

/// (font size px, line height factor) for heading orders 1..=6.
pub fn heading_metrics(order: u8) -> (f32, f32) {
    match order.clamp(1, 6) {
        1 => (34.0, 1.3),
        2 => (26.0, 1.35),
        3 => (22.0, 1.4),
        4 => (18.0, 1.45),
        5 => (16.0, 1.5),
        _ => (14.0, 1.5),
    }
}

impl Styled for Title {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Title {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (fs, lh) = heading_metrics(self.order);
        let fs = fs * theme(cx).scale;
        let el = div()
            .text_size(px(fs))
            .line_height(px(fs * lh))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(surfaces(cx).text));
        let el = crate::style::refine(el, &self.style);
        el.child(self.text)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn heading_scale_is_monotonic_and_clamped() {
        for o in 1..6 {
            assert!(super::heading_metrics(o).0 > super::heading_metrics(o + 1).0);
        }
        assert_eq!(super::heading_metrics(0), super::heading_metrics(1));
        assert_eq!(super::heading_metrics(99), super::heading_metrics(6));
    }
}
