use crate::progress::base::{Progress as BaseProgress, ProgressIndicator, ProgressTrack};
use gpui::{
    Animation, AnimationExt as _, App, Background, ElementId, Hsla, IntoElement, IsZero as _,
    ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, ease_in_out,
    prelude::FluentBuilder, px, relative,
};
use guiraffe_core::ActiveTheme;
use guiraffe_core::props::{Sizable, Size};
use guiraffe_gpui::StyledExt;
use guiraffe_motion::kit::motion::{Transition, transition};
use std::time::Duration;

/// A linear horizontal progress bar element.
#[derive(IntoElement)]
pub struct Progress {
    id: ElementId,
    style: StyleRefinement,
    color: Option<Hsla>,
    value: f32,
    accessibility_label: Option<SharedString>,
    size: Size,
    loading: bool,
}

#[derive(Clone, Debug)]
pub struct ProgressProps {
    pub value: f32,
    pub loading: bool,
    pub color: Option<Hsla>,
    pub accessibility_label: Option<SharedString>,
    pub size: guiraffe_core::Size,
}
impl Default for ProgressProps {
    fn default() -> Self {
        Self {
            value: Default::default(),
            loading: Default::default(),
            color: Default::default(),
            accessibility_label: Default::default(),
            size: guiraffe_core::Size::Md,
        }
    }
}
impl Progress {
    pub fn props(mut self, props: ProgressProps) -> Self {
        self.value = props.value.clamp(0., 100.);
        self.loading = props.loading;
        self.color = props.color;
        self.accessibility_label = props.accessibility_label;
        self.size = props.size.into();
        self
    }
}

impl Progress {
    /// Create a new Progress bar.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            value: Default::default(),
            color: None,
            accessibility_label: None,
            style: StyleRefinement::default(),
            size: Size::default(),
            loading: false,
        }
    }

    /// Enable indeterminate loading animation.
    ///
    /// When `loading` is `true`, the `value` is ignored and an infinite
    /// sliding animation is shown instead.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Set the color of the progress bar.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Set the percentage value of the progress bar.
    ///
    /// The value should be between 0.0 and 100.0.
    pub fn value(mut self, value: f32) -> Self {
        self.value = value.clamp(0., 100.);
        self
    }

    /// Set the accessible name exposed by the progress indicator.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for Progress {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Progress {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bg = self
            .color
            .map(Background::from)
            .unwrap_or(cx.theme().progress_bar.into());
        let value = self.value;
        let loading = self.loading;
        let accessibility_label = self.accessibility_label;
        let reduce_motion = cx.reduce_motion();

        let radius = self.style.corner_radii.clone();
        let inner_style = StyleRefinement {
            corner_radii: radius,
            ..Default::default()
        };

        let (height, pill_radius) = match self.size {
            Size::XSmall => (px(4.), px(2.)),
            Size::Small => (px(6.), px(3.)),
            Size::Medium => (px(8.), px(4.)),
            Size::Large => (px(10.), px(5.)),
            Size::XLarge => (px(12.), px(6.)),
            Size::Size(s) => (s, s / 2.),
        };
        // The bar reads as a pill of half its own height, and squares off with
        // the rest of the UI when the theme has no radius.
        let radius = if cx.theme().radius.is_zero() {
            px(0.)
        } else {
            pill_radius
        };

        let animated_value = transition(
            (self.id.clone(), "indicator"),
            value,
            Transition::new(guiraffe_motion::ControlMotion::global(cx).normal)
                .easing(guiraffe_motion::ControlMotion::global(cx).easing.clone()),
            window,
            cx,
        );

        BaseProgress::new(self.id)
            .value(value)
            .indeterminate(loading)
            .when_some(accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .w_full()
            .relative()
            .h(height)
            .rounded(radius)
            .refine_style(&self.style)
            .child(
                ProgressTrack::new()
                    .absolute()
                    .size_full()
                    .bg(bg.opacity(0.2))
                    .rounded(radius)
                    .refine_style(&inner_style),
            )
            .child(
                ProgressIndicator::new()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .bg(bg)
                    .rounded(radius)
                    .refine_style(&inner_style)
                    .map(|this| {
                        if loading && !reduce_motion {
                            this.with_animation(
                                "progress-loading",
                                Animation::new(Duration::from_secs(1)).repeat(),
                                move |this, delta| {
                                    let start =
                                        relative(ease_in_out(((delta - 0.5) / 0.5).clamp(0., 1.)));
                                    let end = relative(ease_in_out(1.0 - delta));
                                    this.when(delta > 0.5, |this| this.left(start)).right(end)
                                },
                            )
                            .into_any_element()
                        } else if loading {
                            this.left(relative(0.325))
                                .right(relative(0.325))
                                .into_any_element()
                        } else {
                            this.w(relative((animated_value / 100.).clamp(0., 1.)))
                                .into_any_element()
                        }
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_an_explicit_accessibility_label() {
        let plain = Progress::new("upload");
        assert_eq!(plain.accessibility_label, None);

        let named = Progress::new("upload").accessibility_label("Upload progress");
        assert_eq!(
            named.accessibility_label.as_deref(),
            Some("Upload progress")
        );
    }
}

#[doc(hidden)]
pub mod base;
