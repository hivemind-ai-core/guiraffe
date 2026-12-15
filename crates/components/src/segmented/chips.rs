//! The chip engine: rounded, outlined chips with gaps; the selected one is tinted and
//! carries a check mark. Draws [`SegmentedStyle::CHIPS`] (single-select chips).

use guiraffe_core::{
    A11yDisabledExt, ColorName, GuiraffeTheme, Size, StateKind, Variant, protocol::Source,
};
use guiraffe_gpui::{
    Context, IntoElement, MouseButton, ParentElement, SharedString, TestSupportExt, Window,
    component::{Icon, IconName},
    div,
    prelude::*,
    px,
};

use super::{
    SegmentedAction, SegmentedActivation, SegmentedControl, SegmentedOverflow, activate,
    chip_element_id, route, tab_close_id, tooltip,
};
use crate::overflow::{OverflowRow, more_button_id};
use crate::style::hsla;

const CHECK: SharedString = SharedString::new_static("\u{2713}");

impl SegmentedControl {
    pub(super) fn render_chips(
        &mut self,
        size: Size,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let doc = self.doc(cx).clone();
        let style = self.style;
        let t = GuiraffeTheme::global(cx);
        let color = style.selected_color;
        let (on, off) = (
            t.press_colors(Variant::Light, color),
            t.press_colors(Variant::Outline, Some(ColorName::Gray)),
        );
        let dim = t.state(StateKind::Disabled, Variant::Default, None);
        let ring = t.state(StateKind::FocusRing, Variant::Default, None).border;
        let h = (size.control_height() * 0.8).round();
        let gap = (size.spacing() / 2.0).round();
        let vertical = style.is_vertical();
        let ring_on = self.ring_on(window, cx);
        let manual = style.activation == SegmentedActivation::Manual;
        let item_ring = manual.then(|| self.focused.or(doc.selected)).flatten();
        let control_off = self.disabled;
        let role = self.item_role();
        let view = cx.weak_entity();
        let count = doc.len();
        let chips = doc
            .items()
            .iter()
            .enumerate()
            .filter(|(_, item)| !self.hidden.contains(&item.id))
            .map(|(i, item)| {
                let id = item.id;
                let checked = doc.selected == Some(id);
                let off_chip = control_off || item.disabled;
                let colors = if checked { on } else { off };
                // Checked chips outline in their text colour; the border width never
                // changes, only its colour (§12.2).
                let border = if checked {
                    colors.rest.foreground
                } else {
                    colors.rest.border
                };
                let (rest, hover) = (colors.rest, colors.hover);
                let view = view.clone();
                div()
                    .id(chip_element_id(i))
                    .a11y_disabled(off_chip)
                    .test_support()
                    .role(role)
                    .aria_label(item.accessible_name().clone())
                    .aria_selected(checked)
                    .aria_position_in_set(i + 1)
                    .aria_size_of_set(count)
                    .relative()
                    .flex_shrink_0()
                    .h(px(h))
                    .px(px(size.spacing()))
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .rounded_full()
                    .border_1()
                    .border_color(hsla(border))
                    .text_size(px(size.font_size()))
                    .whitespace_nowrap()
                    .map(|el| {
                        if off_chip {
                            el.cursor_not_allowed()
                                .bg(hsla(dim.background))
                                .text_color(hsla(dim.foreground))
                        } else {
                            el.cursor_pointer()
                                .bg(hsla(rest.background))
                                .text_color(hsla(rest.foreground))
                                .hover(move |st| st.bg(hsla(hover.background)))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .on_click({
                                    let view = view.clone();
                                    move |_, window, cx| {
                                        activate(&view, id, Source::Pointer, window, cx)
                                    }
                                })
                        }
                    })
                    .when_some(item.icon.clone(), |el, path| {
                        el.child(Icon::empty().path(path).size(px(size.icon_size())))
                    })
                    .when(item.shows_label(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px((size.font_size() * 0.3).round()))
                                .when(checked, |d| d.child(CHECK))
                                .child(item.label.clone()),
                        )
                    })
                    .when_some(item.badge.clone(), |el, badge| {
                        el.child(div().text_size(px(size.font_size() - 3.)).child(badge))
                    })
                    .when(style.closable && item.closable && !off_chip, |el| {
                        el.child(
                            div()
                                .id(tab_close_id(id))
                                .test_support()
                                .role(guiraffe_gpui::Role::Button)
                                .aria_label(SharedString::from(format!("Close {}", item.label)))
                                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                })
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    route(
                                        &view,
                                        SegmentedAction::close(id),
                                        Source::Pointer,
                                        window,
                                        cx,
                                    )
                                })
                                .child(Icon::new(IconName::Close).size(px(size.icon_size() - 2.))),
                        )
                    })
                    .when_some(item.tooltip_text(false), |el, tip| {
                        el.aria_description(tip.clone()).tooltip(tooltip(tip))
                    })
                    .when(ring_on && item_ring == Some(id), |el| {
                        guiraffe_core::focus_ring(el, true, px(h / 2.), ring)
                    })
            });
        let trailing = self.trailing.clone().map(|t| t(window, cx));
        let root = self
            .decorate(div().id("chips"), cx)
            .flex()
            .gap(px(gap))
            .when(vertical, |el| el.flex_col().items_start())
            .when(style.full_width, |el| el.w_full())
            .min_w_0();
        let root = match style.overflow {
            SegmentedOverflow::Wrap if !vertical => root.flex_wrap().children(chips),
            SegmentedOverflow::Menu => {
                let more = self.more(
                    more_button_id("chips"),
                    "More options",
                    size,
                    Some(h),
                    &doc,
                    cx,
                );
                let pin = doc
                    .selected
                    .and_then(|sel| self.shown_items(&doc).position(|t| t.id == sel));
                root.child(
                    OverflowRow::new(&self.row)
                        .axis(if vertical {
                            guiraffe_gpui::Axis::Vertical
                        } else {
                            guiraffe_gpui::Axis::Horizontal
                        })
                        .spacing(gap)
                        .pins([pin, None])
                        .items(chips)
                        .more(more)
                        .flex_1()
                        .min_w_0()
                        .items_center(),
                )
            }
            SegmentedOverflow::Scroll => root.child(
                div()
                    .id("chips-scroll")
                    .flex()
                    .gap(px(gap))
                    .min_w_0()
                    .map(|d| {
                        if vertical {
                            d.flex_col().overflow_y_scroll()
                        } else {
                            d.overflow_x_scroll()
                        }
                    })
                    .children(chips),
            ),
            _ => root.overflow_hidden().children(chips),
        };
        let root = root.children(trailing);
        guiraffe_core::focus_ring(root, ring_on && !manual, px(h / 2.), ring)
    }
}
