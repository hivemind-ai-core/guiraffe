//! The segment engine: equal-height segments on a track, with a measured indicator layer
//! that slides with a spring (or jumps). Draws [`SegmentedStyle::SEGMENTED`].

use crate::button::Button;
use crate::icon::{Icon, IconName};
use guiraffe_core::props::Sizable;
use guiraffe_core::{
    A11yDisabledExt, ColorName, GuiraffeTheme, Size, StateKind, Variant, protocol::Source,
};
use guiraffe_gpui::{
    Context, IntoElement, MouseButton, ParentElement, SharedString, TestSupportExt, Window, canvas,
    div, linear_color_stop, linear_gradient, prelude::*, px,
};

use super::{
    SegmentBox, SegmentedAction, SegmentedActivation, SegmentedControl, SegmentedOverflow,
    activate, route, segment_element_id, segment_height, segment_icon_gap, segment_pad_x,
    segment_selection, tab_close_id, tooltip,
};
use crate::overflow::{OverflowRow, more_button_id};
use crate::style::{hsla, metrics, radius, shadows, surfaces};

impl SegmentedControl {
    pub(super) fn render_segments(
        &mut self,
        size: Size,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let doc = self.doc(cx).clone();
        // The indicator appears at a segment selected from nothing, and follows a change.
        if doc.selected != self.followed {
            if self.followed.is_none() {
                self.laid_out = false;
            }
            self.reveal = true;
            self.followed = doc.selected;
        }
        let s = surfaces(cx);
        let mode = self.style.overflow;
        let vertical = self.style.is_vertical();
        let pad = metrics::track_pad(size);
        let seg_h = segment_height(size);
        let r = radius(None, cx);
        let ((left, top), (width, height)) = self.indicator.sample(window, cx);
        {
            let mut l = self.layout.borrow_mut();
            l.segments.resize(doc.len(), SegmentBox::default());
        }
        let selected = doc.selected_index();
        let disabled = self.disabled;
        let theme = GuiraffeTheme::global(cx);
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let off = theme.state(StateKind::Disabled, Variant::Default, None);
        let quiet = theme.press_colors(Variant::Subtle, Some(ColorName::Gray));
        let badge = theme.variant(None, Variant::Light);
        let (chip, chip_text) = segment_selection(theme, self.style.selected_color);
        let ring_on = self.ring_on(window, cx);
        let manual = self.style.activation == SegmentedActivation::Manual;
        // Manual activation rings the item with the roving focus; otherwise the group.
        let item_ring = manual.then(|| self.focused.or(doc.selected)).flatten();
        let closable = self.style.closable;
        let count = doc.len();
        let entity = cx.entity();
        let view = cx.weak_entity();
        let role = self.item_role();
        let track = if disabled { off.background } else { s.track };
        self.edges = if mode == SegmentedOverflow::Scroll && !vertical {
            self.scroll_edges()
        } else {
            (false, false)
        };
        let pill = || {
            div()
                .debug_selector(|| "segment-indicator".into())
                .absolute()
                .rounded(r)
                .bg(hsla(chip))
                .shadow(shadows(Size::Xs, cx))
        };
        // Before measurement the selected cell supplies the exact bounds. The
        // first sync jumps to that same rectangle before the spring takes over.
        let mut initial = (!self.laid_out && selected.is_some()).then(|| pill().inset_0());
        let indicator = (self.laid_out && self.shown && !doc.is_empty()).then(|| {
            pill()
                .top(px(top))
                .left(px(left))
                .w(px(width))
                .h(px(height))
        });
        let items = doc
            .items()
            .iter()
            .enumerate()
            .filter(|(_, item)| !self.hidden.contains(&item.id));
        let segments = items.map(|(i, item)| {
            let layout = self.layout.clone();
            let on = selected == Some(i);
            let view = view.clone();
            let id = item.id;
            let off_seg = disabled || item.disabled;
            let shows_label = item.shows_label();
            let focused = ring_on && item_ring == Some(id);
            div()
                .id(segment_element_id(i))
                .a11y_disabled(off_seg)
                .test_support()
                .role(role)
                .aria_label(item.accessible_name().clone())
                .aria_selected(on)
                .aria_toggled(if on {
                    guiraffe_gpui::Toggled::True
                } else {
                    guiraffe_gpui::Toggled::False
                })
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .relative()
                .map(|el| match (vertical, mode) {
                    (true, _) => el.w_full().flex_shrink_0(),
                    (false, SegmentedOverflow::Clip) => el.flex_1(),
                    (false, SegmentedOverflow::Wrap) => el.flex_grow(1.).flex_shrink_0(),
                    (false, SegmentedOverflow::Scroll | SegmentedOverflow::Menu) => {
                        el.flex_shrink_0()
                    }
                })
                .whitespace_nowrap()
                .px(px(segment_pad_x(!shows_label, size)))
                .when(item.icon.is_some() && shows_label, |el| {
                    el.gap(px(segment_icon_gap(size)))
                })
                .h(px(seg_h))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r)
                .text_size(px(size.font_size()))
                .map(|el| {
                    if off_seg {
                        el.cursor_not_allowed().text_color(hsla(off.foreground))
                    } else {
                        let (hover, pressed) = (quiet.hover.background, quiet.pressed);
                        el.cursor_pointer()
                            .text_color(hsla(if on { chip_text } else { s.dimmed }))
                            // The selected segment sits on the raised indicator: no tint.
                            .when(!on, |el| {
                                el.hover(move |st| st.text_color(hsla(s.text)).bg(hsla(hover)))
                                    .active(move |st| st.bg(hsla(pressed.background)))
                            })
                    }
                })
                .when(on, |el| el.children(initial.take()))
                .when_some(item.icon.clone(), |el, path| {
                    el.child(Icon::empty().path(path).size(px(size.icon_size())))
                })
                .when(shows_label, |el| el.child(item.label.clone()))
                .when_some(item.badge.clone(), |el, text| {
                    el.child(
                        div()
                            .px(px(6.))
                            .rounded(px(8.))
                            .text_size(px(size.font_size() - 3.))
                            .bg(hsla(badge.background))
                            .text_color(hsla(badge.foreground))
                            .child(text),
                    )
                })
                .when(closable && item.closable && !off_seg, |el| {
                    let view = view.clone();
                    let hover = quiet.hover.background;
                    el.child(
                        div()
                            .id(tab_close_id(id))
                            .test_support()
                            .role(guiraffe_gpui::Role::Button)
                            .aria_label(SharedString::from(format!("Close {}", item.label)))
                            .rounded(px(3.))
                            .hover(move |st| st.bg(hsla(hover)))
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
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(slot) = layout.borrow_mut().segments.get_mut(i) {
                                *slot = SegmentBox {
                                    x: f32::from(bounds.origin.x),
                                    y: f32::from(bounds.origin.y),
                                    w: f32::from(bounds.size.width),
                                    h: f32::from(bounds.size.height),
                                };
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .when(focused, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(r)
                            .border_1()
                            .border_color(hsla(ring)),
                    )
                })
                // A pointer press selects but never takes keyboard focus (§12.3).
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .when(!off_seg, |el| {
                    el.on_click(move |_, window, cx| {
                        activate(&view, id, Source::Pointer, window, cx)
                    })
                })
        });
        // Prepaints after every segment, so the target is computed once per frame. Its
        // origin is the indicator's container (the scrolled content in Scroll mode).
        let sync = canvas(
            move |bounds, window, cx| {
                let control = entity.read(cx);
                let again = if control.needs_sync(bounds, window, cx) {
                    entity.update(cx, |this, cx| this.sync(bounds, window, cx))
                } else {
                    control.style.overflow == SegmentedOverflow::Scroll
                        && !control.style.is_vertical()
                        && control.scroll_edges() != control.edges
                };
                if again {
                    // Retargeting happens after render sampled the old spring. Notify
                    // on the next frame so paint-time invalidation cannot be consumed
                    // by this frame, and sample() can start driving the animation.
                    let id = entity.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(id));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let root = self
            .decorate(div().id("segmented"), cx)
            .relative()
            .flex()
            .when(vertical, |el| el.flex_col())
            .min_w_0()
            .p(px(pad))
            .rounded(r)
            .bg(hsla(track))
            .when(self.style.full_width, |el| el.w_full());
        let trailing = self.trailing.clone().map(|t| t(window, cx));
        let root = match (mode, vertical) {
            (SegmentedOverflow::Clip, _)
            | (SegmentedOverflow::Scroll, true)
            | (SegmentedOverflow::Wrap, true) => root
                .overflow_hidden()
                .children(indicator)
                .children(segments)
                .child(sync),
            (SegmentedOverflow::Wrap, false) => root
                .flex_wrap()
                .children(indicator)
                .children(segments)
                .child(sync),
            (SegmentedOverflow::Menu, _) => {
                let more = self.more(
                    more_button_id("segmented"),
                    "More options",
                    size,
                    Some(seg_h),
                    &doc,
                    cx,
                );
                let pin = selected.and_then(|sel| {
                    self.shown_items(&doc)
                        .position(|t| doc.index_of(t.id) == Some(sel))
                });
                root.children(indicator)
                    .child(
                        OverflowRow::new(&self.row)
                            .axis(if vertical {
                                guiraffe_gpui::Axis::Vertical
                            } else {
                                guiraffe_gpui::Axis::Horizontal
                            })
                            .fill(self.style.full_width)
                            .pins([pin, None])
                            .items(segments)
                            .more(more)
                            .flex_1()
                            .map(|row| {
                                if vertical {
                                    row.flex_col().min_h_0()
                                } else {
                                    row.min_w_0().items_center()
                                }
                            }),
                    )
                    .child(sync)
            }
            (SegmentedOverflow::Scroll, false) => {
                let (more_left, more_right) = self.edges;
                let fade = seg_h;
                let clear = hsla(track).opacity(0.);
                let arrow = |side: &'static str, icon: IconName, direction: f32| {
                    let view = view.clone();
                    Button::new(SharedString::new_static(side))
                        .variant(crate::button::Variant::Subtle)
                        .icon(icon)
                        .xsmall()
                        .tab_stop(false)
                        .accessibility_label(if direction > 0. {
                            "Scroll left"
                        } else {
                            "Scroll right"
                        })
                        .w(px(seg_h))
                        .h(px(seg_h))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| {
                            if let Some(this) = view.upgrade() {
                                this.update(cx, |this, cx| this.scroll_by(direction, cx));
                            }
                        })
                };
                root.child(
                    div()
                        .id("segmented-scroll")
                        .test_support()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .track_scroll(&self.scroll)
                        .children(indicator)
                        .children(segments)
                        .child(sync),
                )
                .when(more_left, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(pad))
                            .left(px(pad))
                            .h(px(seg_h))
                            .w(px(fade * 1.5))
                            // The arrows sit over the edge segments: presses stop here.
                            .occlude()
                            .flex()
                            .items_center()
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(hsla(track), 0.6),
                                linear_color_stop(clear, 1.),
                            ))
                            .child(arrow("segmented-scroll-left", IconName::ChevronLeft, 1.)),
                    )
                })
                .when(more_right, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(pad))
                            .right(px(pad))
                            .h(px(seg_h))
                            .w(px(fade * 1.5))
                            // The arrows sit over the edge segments: presses stop here.
                            .occlude()
                            .flex()
                            .items_center()
                            .justify_end()
                            .bg(linear_gradient(
                                270.,
                                linear_color_stop(hsla(track), 0.6),
                                linear_color_stop(clear, 1.),
                            ))
                            .child(arrow("segmented-scroll-right", IconName::ChevronRight, -1.)),
                    )
                })
            }
        };
        let root = root.children(trailing);
        // Last: the ring paints over the segments, outside the box (§12.2).
        guiraffe_core::focus_ring(root, ring_on && !manual, r, ring)
    }
}
