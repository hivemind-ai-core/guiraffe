use gpui::{
    AnyElement, App, Hsla, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder, px, relative,
};

use crate::icon::Icon;
use crate::styled::ThemeStyled as _;
use guiraffe_core::ActiveTheme;
use guiraffe_core::props::{Sizable, Size};
use guiraffe_gpui::{StyledExt, h_flex};

#[derive(Default, Clone)]
enum BadgeVariant {
    #[default]
    Number,
    Dot,
    Icon(Box<Icon>),
}

/// A badge for displaying a count, dot, or icon on an element.
#[derive(IntoElement)]
pub struct Badge {
    style: StyleRefinement,
    count: usize,
    max: usize,
    variant: BadgeVariant,
    children: Vec<AnyElement>,
    color: Option<Hsla>,
    size: Size,
}

#[derive(Clone, Debug)]
pub struct BadgeProps {
    pub count: usize,
    pub max: usize,
    pub dot: bool,
    pub size: guiraffe_core::Size,
    pub color: Option<Hsla>,
}
impl Default for BadgeProps {
    fn default() -> Self {
        Self {
            count: Default::default(),
            max: 99,
            dot: Default::default(),
            size: guiraffe_core::Size::Md,
            color: Default::default(),
        }
    }
}
impl Badge {
    pub fn props(mut self, props: BadgeProps) -> Self {
        self.count = props.count;
        self.max = props.max;
        if props.dot {
            self.variant = BadgeVariant::Dot;
        } else if matches!(self.variant, BadgeVariant::Dot) {
            self.variant = BadgeVariant::Number;
        }
        self.size = props.size.into();
        self.color = props.color;
        self
    }
}

impl Badge {
    /// Create a new badge.
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            count: 0,
            max: 99,
            variant: Default::default(),
            color: None,
            children: Vec::new(),
            size: Size::default(),
        }
    }

    /// Set to use [`BadgeVariant::Dot`] to show a dot.
    pub fn dot(mut self) -> Self {
        self.variant = BadgeVariant::Dot;
        self
    }

    /// Set to use [`BadgeVariant::Number`] to show a count.
    ///
    /// If count is 0, the badge will be hidden.
    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    /// Set to use [`BadgeVariant::Icon`] to show an icon.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.variant = BadgeVariant::Icon(Box::new(icon.into()));
        self
    }

    /// Set the maximum count to show (Only if [`BadgeVariant::Number`] is used).
    pub fn max(mut self, max: usize) -> Self {
        self.max = max;
        self
    }

    /// Set the color (background) of the badge.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl ParentElement for Badge {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Sizable for Badge {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let visible = match self.variant {
            BadgeVariant::Number => self.count > 0,
            BadgeVariant::Dot | BadgeVariant::Icon(_) => true,
        };

        let (size, text_size) = match self.size {
            Size::XLarge => (px(32.), px(18.)),
            Size::Large => (px(24.), px(14.)),
            Size::Medium | Size::Size(_) => (px(16.), px(10.)),
            Size::Small | Size::XSmall => (px(10.), px(8.)),
        };

        div()
            .relative()
            .refine_style(&self.style)
            .children(self.children)
            .when(visible, |this| {
                this.child(
                    h_flex()
                        .absolute()
                        .justify_center()
                        .items_center()
                        .rounded_full_style(cx)
                        .bg(self.color.unwrap_or(cx.theme().red))
                        .text_color(gpui::white())
                        .text_size(text_size)
                        .map(|this| match self.variant {
                            BadgeVariant::Dot => this.top_0().right_0().size(px(6.)),
                            BadgeVariant::Number => {
                                let count = if self.count > self.max {
                                    format!("{}+", self.max)
                                } else {
                                    self.count.to_string()
                                };

                                let (top, left) = match self.size {
                                    Size::XLarge => (px(6.), px(count.len() as f32)),
                                    Size::Large => (px(2.), -px(count.len() as f32)),
                                    Size::Medium | Size::Size(_) => {
                                        (-px(3.), -px(3.) * count.len())
                                    }
                                    Size::Small | Size::XSmall => (-px(4.), -px(4.) * count.len()),
                                };

                                this.top(top)
                                    .right(left)
                                    .py_0p5()
                                    .px_0p5()
                                    .min_w_3p5()
                                    .text_size(px(10.))
                                    .line_height(relative(1.))
                                    .child(count)
                            }
                            BadgeVariant::Icon(icon) => this
                                .right_0()
                                .bottom_0()
                                .size(size)
                                .border_1()
                                .border_color(cx.theme().background)
                                .child(*icon),
                        }),
                )
            })
    }
}

impl Default for Badge {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_and_builders_share_badge_presentation() {
        let color = gpui::hsla(0.5, 0.6, 0.7, 1.0);
        let built = Badge::new().count(12).max(9).color(color).dot();
        let configured = Badge::new().props(BadgeProps {
            count: 12,
            max: 9,
            color: Some(color),
            dot: true,
            ..Default::default()
        });
        assert_eq!(configured.count, built.count);
        assert_eq!(configured.max, built.max);
        assert_eq!(configured.color, built.color);
        assert_eq!(configured.size, built.size);
        assert!(matches!(configured.variant, BadgeVariant::Dot));
        let reset = configured.props(BadgeProps::default()).count(4);
        assert_eq!(reset.count, 4);
        assert!(matches!(reset.variant, BadgeVariant::Number));
    }
}
