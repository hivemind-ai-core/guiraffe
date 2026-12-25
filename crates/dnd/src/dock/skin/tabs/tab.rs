use super::base;
use guiraffe_core::ActiveTheme;
use guiraffe_core::props::Selectable;
use guiraffe_gpui::h_flex;
use guiraffe_gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px, relative,
};
use std::rc::Rc;
type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
#[derive(IntoElement)]
pub struct Tab {
    base: base::Tab,
    selected: bool,
    suffix: Option<AnyElement>,
    children: Vec<AnyElement>,
    pub(super) on_click: Option<Handler>,
}
impl Tab {
    pub fn new() -> Self {
        Self {
            base: base::Tab::new(0usize),
            selected: false,
            suffix: None,
            children: Vec::new(),
            on_click: None,
        }
    }
    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }
    pub fn on_click(
        mut self,
        callback: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    pub(super) fn position(mut self, ix: usize, count: usize, prefix: bool) -> Self {
        self.base = self.base.id(ix).set_position(ix + 1, count);
        if ix != 0 || prefix {
            self.base = self.base.border_l_1();
        }
        self
    }
}
impl ParentElement for Tab {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Selectable for Tab {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl InteractiveElement for Tab {
    fn interactivity(&mut self) -> &mut guiraffe_gpui::Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Tab {}

impl Styled for Tab {
    fn style(&mut self) -> &mut guiraffe_gpui::StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Tab {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let inner = h_flex()
            .flex_1()
            .h(px(30.))
            .line_height(relative(1.25))
            .whitespace_nowrap()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .flex_shrink_0()
            .px(px(12.))
            .children(self.children);
        self.base
            .selected(self.selected)
            .relative()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .flex_shrink_0()
            .h(px(32.))
            .overflow_hidden()
            .text_sm()
            .rounded(px(0.))
            .border_r_1()
            .text_color(theme.tab_foreground)
            .bg(guiraffe_gpui::transparent_black())
            .border_color(guiraffe_gpui::transparent_black())
            .styles(|styles| {
                styles.selected(|style| {
                    style
                        .text_color(theme.tab_active_foreground)
                        .bg(theme.tab_active)
                        .border_color(theme.border)
                })
            })
            .hover(|style| {
                if self.selected {
                    style
                } else {
                    style.text_color(theme.tab_active_foreground)
                }
            })
            .child(inner)
            .when_some(self.suffix, |el, suffix| el.child(div().child(suffix)))
            .when_some(self.on_click, |el, handler| {
                el.on_click(move |event, window, cx| handler(event, window, cx))
            })
    }
}
