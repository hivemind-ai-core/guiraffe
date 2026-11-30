//! The row engine: items painted with their own selection (an underline, a bar on a
//! vertical strip's inner edge, or a pill on a track) and a roving focus ring. Draws
//! [`SegmentedStyle::TABS`], [`SegmentedStyle::TABS_VERTICAL`] and
//! [`SegmentedStyle::PILL_TABS`].

use gpui_kit::{
    Context, IntoElement, MouseButton, ParentElement, SharedString, TestSupportExt, Window,
    component::{Icon, IconName},
    div,
    prelude::*,
    px,
};
use guiraffe_core::{A11yDisabledExt, GuiraffeTheme, Size, StateKind, Variant, protocol::Source};

use super::{
    SegmentedAction, SegmentedControl, SegmentedIndicator, SegmentedLook, SegmentedOverflow,
    activate, route, strip_width, tab_close_id, tab_element_id, tab_metrics, tab_selection,
    tabs_more_id, tooltip,
};
use crate::overflow::OverflowRow;

impl SegmentedControl {
    pub(super) fn render_row(
        &mut self,
        size: Size,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let doc = self.doc(cx).clone();
        let theme = GuiraffeTheme::global(cx).clone();
        let s = theme.surfaces();
        let style = self.style;
        let selection = tab_selection(&theme, style.selected_color);
        let accent = selection.indicator.to_hsla();
        let hover = theme
            .state(StateKind::Hover, Variant::Subtle, None)
            .background
            .to_hsla();
        let disabled = theme
            .state(StateKind::Disabled, Variant::Subtle, None)
            .foreground
            .to_hsla();
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border
            .to_hsla();
        let ring_on = self.ring_on(window, cx);
        let badge_bg = theme.variant(None, Variant::Light).background.to_hsla();
        let badge_fg = theme.variant(None, Variant::Light).foreground.to_hsla();
        let m = tab_metrics(size);
        let pill = style.look == SegmentedLook::Track;
        let marked = style.indicator != SegmentedIndicator::None;
        let (chip, chip_label) = (selection.chip.to_hsla(), selection.chip_label.to_hsla());
        let coloured = style.selected_color.or(theme.selected).is_some();
        let radius = theme.default_radius.radius();
        let control_off = self.disabled;
        // Pills sit inside the track's padding, so they are a little shorter than the row.
        let inset = if pill { (m.gap / 3.).max(2.) } else { 0. };
        let tab_height = m.height - 2. * inset;
        let vertical = style.is_vertical();
        let strip = strip_width(&style, size);
        let role = self.item_role();
        // A tab's rounded corners face away from the baseline (or the strip's inner edge).
        let round = move |d: gpui_kit::Div| {
            if pill {
                d.rounded(px(radius))
            } else if vertical {
                d.rounded_r(px(radius))
            } else {
                d.rounded_t(px(radius))
            }
        };
        let view = cx.weak_entity();
        let shown: Vec<&super::SegmentedItem> = self.shown_items(&doc).collect();
        let menu = (style.overflow == SegmentedOverflow::Menu).then(|| {
            let index = |id: Option<super::SegmentId>| {
                id.and_then(|id| shown.iter().position(|t| t.id == id))
            };
            let keyboard = self.focus.is_focused(window);
            let pins = [
                index(doc.selected),
                if keyboard { index(self.focused) } else { None },
            ];
            let entries = self.menu_entries(&doc);
            let more = self.more(
                tabs_more_id(),
                "More tabs",
                size,
                None,
                entries,
                doc.selected,
                cx,
            );
            (pins, more)
        });
        let count = shown.len();
        let tabs = shown.into_iter().enumerate().map(|(i, tab)| {
            let selected = doc.selected == Some(tab.id);
            let focused = ring_on && self.focused.or(doc.selected) == Some(tab.id);
            let id = tab.id;
            let off = control_off || tab.disabled;
            let select = {
                let view = view.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
                    activate(&view, id, Source::Pointer, window, cx)
                }
            };
            div()
                .id(tab_element_id(tab.id))
                .a11y_disabled(off)
                .test_support()
                .role(role)
                .aria_label(tab.accessible_name().clone())
                .aria_selected(selected)
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .relative()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .h(px(tab_height))
                .map(|d| {
                    if vertical {
                        // Fixed strip: the tab fills it and its label ellipsizes.
                        d.w_full().min_w_0().px(px(m.gap))
                    } else if style.full_width {
                        d.flex_1().justify_center().px(px(m.pad_x))
                    } else {
                        d.px(px(m.pad_x))
                    }
                })
                .map(|d| {
                    if pill {
                        d.rounded(px(radius))
                    } else if vertical {
                        d.rounded_r(px(radius))
                    } else {
                        d.rounded_t(px(radius))
                    }
                })
                .when_some(tab.tooltip_text(vertical), |d, tip| d.tooltip(tooltip(tip)))
                .when(pill && marked && selected, |d| d.bg(chip))
                .text_color(if off {
                    disabled
                } else if selected && pill && marked {
                    chip_label
                } else if selected {
                    s.text.to_hsla()
                } else {
                    s.dimmed.to_hsla()
                })
                .when(selected, |d| d.font_weight(gpui_kit::FontWeight::SEMIBOLD))
                .map(|d| {
                    if off {
                        d.cursor_not_allowed()
                    } else {
                        d.cursor_pointer()
                            // A coloured chip keeps its fill under the pointer.
                            .when(!(pill && selected && coloured), |d| {
                                d.hover(move |st| st.bg(hover))
                            })
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(select)
                    }
                })
                .when_some(tab.icon.clone(), |d, path| {
                    d.child(Icon::empty().path(path).size(px(m.icon)))
                })
                .when(tab.shows_label(), |d| {
                    if vertical {
                        d.child(div().flex_1().min_w_0().truncate().child(tab.label.clone()))
                    } else {
                        d.child(tab.label.clone())
                    }
                })
                .when_some(tab.badge.clone(), |d, badge| {
                    d.child(
                        div()
                            .px(px(6.))
                            .rounded(px(8.))
                            .text_size(px(m.badge_font))
                            .bg(badge_bg)
                            .text_color(badge_fg)
                            .child(badge),
                    )
                })
                .when(style.closable && tab.closable && !off, |d| {
                    let view = view.clone();
                    d.child(
                        div()
                            .id(tab_close_id(id))
                            .test_support()
                            .role(gpui_kit::Role::Button)
                            .aria_label(SharedString::from(format!("Close {}", tab.label)))
                            .rounded(px(3.))
                            .hover(move |st| st.bg(hover))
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
                            .child(Icon::new(IconName::Close).size(px(m.icon - 4.))),
                    )
                })
                // Underline selection: an accent underline (a shape cue, not colour alone);
                // pill selection is the raised chip plus the semibold label.
                .when(selected && marked && !pill, |d| {
                    d.child(div().absolute().bg(accent).map(|bar| {
                        if vertical {
                            // On the strip's inner (leading) edge.
                            bar.left_0().top_0().bottom_0().w(px(2.))
                        } else {
                            bar.left_0().right_0().bottom_0().h(px(2.))
                        }
                    }))
                })
                // Focus ring as an overlay: focus never changes layout.
                .when(focused, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .map(round)
                            .border_1()
                            .border_color(ring),
                    )
                })
        });
        let trailing = self.trailing.clone().map(|t| t(window, cx));
        let root = self
            .decorate(div().id("tabs"), cx)
            .flex()
            .when(vertical, |strip_el| {
                strip_el.flex_col().w(px(strip)).flex_shrink_0()
            })
            .when(style.full_width && !vertical, |row| row.w_full())
            .map(|row| {
                if pill {
                    row.when(!vertical, |r| r.items_center())
                        .gap(px(inset))
                        .p(px(inset))
                        .rounded(px(radius + inset))
                        .bg(s.track.to_hsla())
                } else if vertical {
                    row.border_l_1().border_color(s.border.to_hsla())
                } else {
                    row.items_end()
                        .border_b_1()
                        .border_color(s.border.to_hsla())
                }
            })
            .text_size(px(m.font));
        let root = match (menu, style.overflow) {
            (Some((pins, more)), _) => root.min_w_0().child(
                OverflowRow::new(&self.row)
                    .axis(if vertical {
                        gpui_kit::Axis::Vertical
                    } else {
                        gpui_kit::Axis::Horizontal
                    })
                    .fill(style.full_width)
                    .spacing(inset)
                    .pins(pins)
                    .items(tabs)
                    .more(more)
                    .map(|row| {
                        if vertical {
                            row.flex_col().min_h_0()
                        } else if pill {
                            row.items_center().min_w_0()
                        } else {
                            row.items_end().min_w_0()
                        }
                    }),
            ),
            (None, SegmentedOverflow::Wrap) => root.flex_wrap().children(tabs),
            (None, SegmentedOverflow::Scroll) => root.min_w_0().child(
                div()
                    .id("tabs-scroll")
                    .flex()
                    .gap(px(inset))
                    .min_w_0()
                    .map(|d| {
                        if vertical {
                            d.flex_col().min_h_0().overflow_y_scroll()
                        } else {
                            d.items_end().overflow_x_scroll()
                        }
                    })
                    .children(tabs),
            ),
            (None, _) => root.children(tabs),
        };
        root.children(trailing)
    }
}
