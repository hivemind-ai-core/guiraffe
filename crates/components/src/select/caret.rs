use crate::icon::Icon;
use crate::icon::IconName;
use guiraffe_core::props::{Sizable as _, Size};
use guiraffe_gpui::{
    App, Hsla, IntoElement, RenderOnce, Styled as _, Window, prelude::FluentBuilder as _,
};

/// The chevron at the end of a dropdown trigger.
#[derive(IntoElement)]
pub(crate) struct Caret {
    size: Size,
    color: Option<Hsla>,
}

impl Caret {
    /// A caret sized for its trigger.
    pub(crate) fn new(size: Size) -> Self {
        Self { size, color: None }
    }

    /// Set the caret color.
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Caret {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Icon::new(IconName::ChevronDown)
            .with_size(match self.size {
                Size::XSmall => Size::XSmall,
                Size::Small => Size::Small,
                _ => Size::Medium,
            })
            .when_some(self.color, |this, color| this.text_color(color))
    }
}
