//! A tooltip its host shows and places.
use super::Tooltip;
use crate::kit::base::TestSupportExt as _;
use crate::position::{FloatingOptions, Rect, position};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Window, div, px,
};
use guiraffe_core::{GuiraffeTheme, Size};

/// A [`Tooltip`] beside `anchor`, a rectangle in window coordinates, for as long as its host
/// draws it. It flips and shifts to stay in the window.
#[derive(IntoElement)]
pub struct FloatingTooltip {
    id: ElementId,
    tooltip: Tooltip,
    anchor: Rect,
    options: FloatingOptions,
}

impl FloatingTooltip {
    /// `tooltip` is a [`Tooltip`] or its text.
    pub fn new(id: impl Into<ElementId>, tooltip: impl Into<Tooltip>, anchor: Rect) -> Self {
        Self {
            id: id.into(),
            tooltip: tooltip.into(),
            anchor,
            options: FloatingOptions {
                gap: Size::Sm.radius(),
                padding: Size::Md.radius(),
                arrow_padding: Size::Md.radius(),
                ..Default::default()
            },
        }
    }

    /// Which side it takes, how far off, and whether it flips and shifts.
    pub fn options(mut self, options: FloatingOptions) -> Self {
        self.options = options;
        self
    }
}

impl RenderOnce for FloatingTooltip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx);
        let colors = theme.surfaces();
        let surface = div()
            .bg(colors.surface.to_hsla())
            .border_1()
            .border_color(colors.border.to_hsla())
            .shadow_sm()
            .text_color(colors.text.to_hsla())
            .p(px(Size::Xs.spacing()))
            .rounded(px(theme.default_radius.radius()));
        let content = div()
            .id(self.id)
            .test_support()
            .child(self.tooltip.fill(surface, window, cx));
        FloatingPositioner {
            anchor: self.anchor,
            options: self.options,
            child: content.into_any_element(),
        }
    }
}

struct FloatingPositioner {
    anchor: Rect,
    options: FloatingOptions,
    child: AnyElement,
}
impl IntoElement for FloatingPositioner {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl gpui::Element for FloatingPositioner {
    type RequestLayoutState = gpui::LayoutId;
    type PrepaintState = bool;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let child = self.child.request_layout(window, cx);
        let layout = window.request_layout(
            gpui::Style {
                position: gpui::Position::Absolute,
                ..Default::default()
            },
            [child],
            cx,
        );
        (layout, child)
    }
    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let measured = window.layout_bounds(*child);
        let viewport = window.viewport_size();
        let Some(resolved) = position(
            self.anchor,
            (measured.size.width.into(), measured.size.height.into()),
            Rect {
                x: 0.,
                y: 0.,
                width: viewport.width.into(),
                height: viewport.height.into(),
            },
            self.options,
        ) else {
            return false;
        };
        let offset = gpui::point(
            px(resolved.x) - bounds.origin.x,
            px(resolved.y) - bounds.origin.y,
        );
        window.with_element_offset(offset, |window| {
            self.child.prepaint(window, cx);
        });
        true
    }
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut Self::RequestLayoutState,
        visible: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *visible {
            self.child.paint(window, cx);
        }
    }
}
