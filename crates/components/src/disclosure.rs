//! One disclosure component: titled items whose bodies open and close, styled by a
//! [`DisclosureStyle`]. The presets [`DisclosureStyle::ACCORDION`] and
//! [`DisclosureStyle::EXPANDING_LIST`] are the former `Accordion` and `ExpandingList`.

use crate::disclosure_motion;
use std::rc::Rc;

use gpui_component::{Icon, IconName};
use guiraffe_core::{A11yDisabledExt, GuiraffeTheme, Press, PressableExt, Size, keyed_focus};
use guiraffe_gpui::{
    base::{
        Accordion as KitAccordion, AccordionHeader, AccordionItem as KitItem, AccordionPanel,
        AccordionTrigger, MotionReveal,
    },
    prelude::*,
    *,
};

use guiraffe_motion::{Animated, Spring, Timing};

use crate::style::{hsla, radius, shadows, surfaces};

/// A reusable body factory, invoked when its disclosure panel is mounted.
pub type DisclosureBody = Rc<dyn Fn() -> AnyElement>;

pub struct DisclosureItem {
    pub title: SharedString,
    pub body: DisclosureBody,
    pub disabled: bool,
}

impl DisclosureItem {
    pub fn new(title: impl Into<SharedString>, body: impl Fn() -> AnyElement + 'static) -> Self {
        Self {
            title: title.into(),
            body: Rc::new(body),
            disabled: false,
        }
    }
}

/// How the items are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisclosureVariant {
    /// Separate bordered cards with a gap between them.
    Separated,
    /// One bordered container with dividers between the items.
    #[default]
    Contained,
    /// As `Contained`, with a filled item background.
    Filled,
    /// Elevated cards; the open card rises out of the column with a shadow.
    Rising,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChevronPosition {
    Start,
    #[default]
    End,
}

/// The height of an open body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyHeight {
    /// The body's own height.
    Natural,
    /// A fixed body height in pixels; taller content scrolls. With the `Rising` variant
    /// the control also reserves room for one open body, so opening and closing moves its
    /// items without moving the host's other children.
    Reserved(f32),
}

/// The look and behaviour of a [`Disclosure`]. Plain data: start from a preset and override
/// any field, e.g. `DisclosureStyle { multiple: true, ..DisclosureStyle::ACCORDION }`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisclosureStyle {
    pub variant: DisclosureVariant,
    pub chevron: ChevronPosition,
    /// Several items may be open at once; otherwise opening one closes the other.
    pub multiple: bool,
    pub body: BodyHeight,
    /// Wraps each trigger in a heading of this level (the trigger stays the button).
    pub heading_level: Option<usize>,
    /// Escape inside the control closes every open item.
    pub escape_closes: bool,
    /// Whether triggers take Tab focus; `None` follows the platform default.
    pub focusable: Option<bool>,
}

impl DisclosureStyle {
    /// Sections in one bordered container, one open at a time, heading level 3
    /// (document kind `accordion`).
    pub const ACCORDION: Self = Self {
        variant: DisclosureVariant::Contained,
        chevron: ChevronPosition::End,
        multiple: false,
        body: BodyHeight::Natural,
        heading_level: Some(3),
        escape_closes: false,
        focusable: None,
    };

    /// Elevated cards, one open at a time, with a reserved 100px body so siblings do not
    /// move; Escape closes (document kind `expanding-list`).
    pub const EXPANDING_LIST: Self = Self {
        variant: DisclosureVariant::Rising,
        chevron: ChevronPosition::End,
        multiple: false,
        body: BodyHeight::Reserved(100.),
        heading_level: None,
        escape_closes: true,
        focusable: None,
    };
}

impl Default for DisclosureStyle {
    fn default() -> Self {
        Self::ACCORDION
    }
}

/// The open set changed by a user gesture or `set_open`. Sorted, without duplicates; a
/// style without `multiple` has at most one index in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisclosureChange(pub Vec<usize>);

/// Sorts, dedups and bounds an open set for `len` items.
pub(crate) fn normalize(mut open: Vec<usize>, len: usize, multiple: bool) -> Vec<usize> {
    open.retain(|&index| index < len);
    open.sort_unstable();
    open.dedup();
    if !multiple {
        open.truncate(1);
    }
    open
}

/// The open set after the user toggles `index`.
pub(crate) fn toggled(open: &[usize], index: usize, multiple: bool) -> Vec<usize> {
    let mut next = open.to_vec();
    match next.binary_search(&index) {
        Ok(position) => {
            next.remove(position);
        }
        Err(position) if multiple => next.insert(position, index),
        Err(_) => next = vec![index],
    }
    next
}

/// Titled items whose bodies open and close with spring motion.
pub struct Disclosure {
    items: Vec<DisclosureItem>,
    style: DisclosureStyle,
    open: Vec<usize>,
    controlled: bool,
    progress: Vec<Animated<f32>>,
    /// The element id prefix of the triggers: it never changes, so it is built
    /// once instead of for every trigger of every frame.
    trigger_prefix: SharedString,
}

impl EventEmitter<DisclosureChange> for Disclosure {}

fn springs(len: usize) -> Vec<Animated<f32>> {
    vec![Animated::new(0., Timing::Spring(Spring::SNAPPY)); len]
}

impl Disclosure {
    pub fn new(
        items: Vec<DisclosureItem>,
        style: DisclosureStyle,
        default_open: Vec<usize>,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let mut this = Self {
                progress: springs(items.len()),
                items,
                style,
                open: Vec::new(),
                controlled: false,
                trigger_prefix: format!("disclosure-{}", cx.entity_id().as_u64()).into(),
            };
            this.open = normalize(default_open, this.items.len(), style.multiple);
            for &index in &this.open {
                if let Some(progress) = this.progress.get_mut(index) {
                    progress.jump(1.);
                }
            }
            this
        })
    }

    /// The open items, sorted.
    pub fn open(&self) -> &[usize] {
        &self.open
    }

    /// Sets the open items as the host and emits [`DisclosureChange`] when they change.
    /// Ignored while controlled.
    pub fn set_open(&mut self, open: Vec<usize>, cx: &mut Context<Self>) {
        let next = normalize(open, self.items.len(), self.style.multiple);
        if self.controlled || next == self.open {
            return;
        }
        self.open.clone_from(&next);
        self.sync_progress(cx);
        cx.emit(DisclosureChange(next));
    }

    /// Supply the authoritative value, or pass None to resume internal state. Gestures
    /// then only emit requests. Does not emit.
    pub fn set_controlled(&mut self, value: Option<Vec<usize>>, cx: &mut Context<Self>) {
        self.controlled = value.is_some();
        if let Some(value) = value {
            self.open = normalize(value, self.items.len(), self.style.multiple);
        }
        self.sync_progress(cx);
    }

    pub fn style(&self) -> DisclosureStyle {
        self.style
    }

    /// Replaces the style; a one-open style keeps the first open item.
    pub fn set_style(&mut self, style: DisclosureStyle, cx: &mut Context<Self>) {
        self.style = style;
        let open = std::mem::take(&mut self.open);
        self.open = normalize(open, self.items.len(), style.multiple);
        self.sync_progress(cx);
    }

    pub fn update_style(&mut self, f: impl FnOnce(&mut DisclosureStyle), cx: &mut Context<Self>) {
        let mut style = self.style;
        f(&mut style);
        self.set_style(style, cx);
    }

    /// Replaces the items, keeping the open indices that still exist. Does not emit.
    pub fn set_items(&mut self, items: Vec<DisclosureItem>, cx: &mut Context<Self>) {
        self.items = items;
        self.progress = springs(self.items.len());
        let open = std::mem::take(&mut self.open);
        self.open = normalize(open, self.items.len(), self.style.multiple);
        for &index in &self.open {
            if let Some(progress) = self.progress.get_mut(index) {
                progress.jump(1.);
            }
        }
        cx.notify();
    }

    fn sync_progress(&mut self, cx: &mut Context<Self>) {
        for (index, progress) in self.progress.iter_mut().enumerate() {
            progress.set(if self.open.contains(&index) { 1. } else { 0. }, cx);
        }
        cx.notify();
    }

    /// A user request for a new open set.
    fn request(&mut self, next: Vec<usize>, cx: &mut Context<Self>) {
        if !self.controlled {
            self.open.clone_from(&next);
            self.sync_progress(cx);
        }
        cx.emit(DisclosureChange(next));
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.items.get(index).is_none_or(|item| item.disabled) {
            return;
        }
        let next = toggled(&self.open, index, self.style.multiple);
        self.request(next, cx);
    }

    fn chevron(open: bool) -> Icon {
        Icon::new(if open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        })
    }

    fn title(item: &DisclosureItem, chevron: ChevronPosition, open: bool) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .when(chevron == ChevronPosition::Start, |el| {
                el.child(Self::chevron(open))
            })
            .child(div().flex_1().child(item.title.clone()))
            .when(chevron == ChevronPosition::End, |el| {
                el.child(Self::chevron(open))
            })
    }

    fn render_sections(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut needs_frame = false;
        let surface = surfaces(cx);
        let radius = radius(None, cx);
        let style = self.style;
        let separated = style.variant == DisclosureVariant::Separated;
        let colors = disclosure_motion::trigger_colors(GuiraffeTheme::global(cx));
        let id = cx.entity_id();
        let trigger_prefix = self.trigger_prefix.clone();
        let mut rows = Vec::with_capacity(self.items.len());
        for (index, (item, progress)) in self.items.iter().zip(&mut self.progress).enumerate() {
            let open = self.open.contains(&index);
            let p = disclosure_motion::progress(progress, &mut needs_frame, cx);
            let trigger_id = ElementId::from((trigger_prefix.clone(), index));
            let focus = keyed_focus(trigger_id.clone(), window, cx);
            let press = Press::new(colors)
                .label(item.title.clone())
                .disabled(item.disabled)
                .focusable(style.focusable)
                .radius(radius);
            let title = Self::title(item, style.chevron, open).py_2();
            let body = (item.body)();
            let body = match style.body {
                BodyHeight::Natural => body,
                BodyHeight::Reserved(height) => div()
                    .id(("disclosure-body", index))
                    .h(px(height.max(0.)))
                    .overflow_y_scroll()
                    .child(body)
                    .into_any_element(),
            };
            let kit_item =
                KitItem::new()
                    .flex()
                    .flex_col()
                    .open(open)
                    .when(open || p != 0., |el| {
                        el.panel(
                            AccordionPanel::new()
                                .id(("accordion-panel", index))
                                .keep_mounted(true)
                                .child(MotionReveal::new(
                                    ("accordion-content", index),
                                    p,
                                    div().px_3().pb_3().child(body).into_any_element(),
                                )),
                        )
                    });
            // Kit's trigger can suppress activation but cannot project AccessKit's
            // disabled state. Use the shared Press adapter for an inert heading.
            let row = if item.disabled {
                let trigger = div()
                    .id(trigger_id)
                    .a11y_disabled(true)
                    .test_support()
                    .aria_expanded(open)
                    .rounded(radius)
                    .child(title)
                    .press(&press, &focus, window);
                let heading = match style.heading_level {
                    Some(level) => div()
                        .child(
                            div()
                                .id(("accordion-heading", index))
                                .role(Role::Heading)
                                .aria_level(level)
                                .child(trigger),
                        )
                        .into_any_element(),
                    None => trigger.into_any_element(),
                };
                div().child(heading).child(kit_item)
            } else {
                let trigger = AccordionTrigger::new(trigger_id)
                    .open(open)
                    .rounded(radius)
                    .child(title)
                    .press(&press, &focus, window)
                    .on_press(
                        false,
                        cx.listener(move |this, _, _, cx| this.toggle(index, cx)),
                    );
                let header = AccordionHeader::new(trigger).id(("accordion-heading", index));
                let header = match style.heading_level {
                    Some(level) => header.level(level),
                    None => header,
                };
                div().child(kit_item.header(header))
            };
            rows.push(
                row.flex()
                    .flex_col()
                    .when(separated, |el| {
                        el.border_1()
                            .border_color(hsla(surface.border))
                            .rounded(radius)
                    })
                    .when(!separated && index != 0, |el| {
                        el.border_t_1().border_color(hsla(surface.border))
                    })
                    .when(style.variant == DisclosureVariant::Filled, |el| {
                        el.bg(hsla(surface.track))
                    }),
            );
        }
        let element = KitAccordion::new(("accordion", id.as_u64() as usize))
            .flex()
            .flex_col()
            .w_full()
            .when(separated, |el| el.gap_2())
            .when(!separated, |el| {
                el.border_1()
                    .border_color(hsla(surface.border))
                    .rounded(radius)
            })
            .when(style.escape_closes, |el| {
                el.on_key_down(cx.listener(Self::escape))
            })
            .children(rows);
        disclosure_motion::schedule(needs_frame, cx.entity_id(), window);
        element.into_any_element()
    }

    fn escape(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && !self.open.is_empty() {
            self.request(Vec::new(), cx);
            cx.stop_propagation();
        }
    }

    fn render_rising(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut needs_frame = false;
        let colors = disclosure_motion::trigger_colors(GuiraffeTheme::global(cx));
        let surface = surfaces(cx);
        let corner = radius(None, cx);
        let id = cx.entity_id().as_u64();
        let trigger_prefix = self.trigger_prefix.clone();
        let style = self.style;
        let row_height = px(40.);
        let vertical_gap = px(8.);
        let reserved = match style.body {
            BodyHeight::Reserved(_) if self.items.is_empty() => Some(px(0.)),
            BodyHeight::Reserved(height) => Some(
                (row_height + px(2.)) * self.items.len() as f32
                    + px(height.max(0.))
                    + vertical_gap * 2.,
            ),
            BodyHeight::Natural => None,
        };
        let mut cards = Vec::with_capacity(self.items.len());
        for (index, (item, progress)) in self.items.iter().zip(&mut self.progress).enumerate() {
            let p = disclosure_motion::progress(progress, &mut needs_frame, cx).clamp(0., 1.);
            let open = self.open.contains(&index);
            let trigger = ElementId::from((trigger_prefix.clone(), index));
            let focus = keyed_focus(trigger.clone(), window, cx);
            let press = Press::new(colors)
                .label(item.title.clone())
                .focusable(style.focusable)
                .disabled(item.disabled)
                .radius(corner);
            let gap = vertical_gap * p;
            let trigger = div()
                .id(trigger)
                .debug_selector(move || format!("expanding-trigger-{index}"))
                .a11y_disabled(item.disabled)
                .test_support()
                .aria_expanded(open)
                .h(row_height)
                .rounded(corner)
                .flex()
                .items_center()
                .child(Self::title(item, style.chevron, open).flex_1())
                .press(&press, &focus, window)
                .on_press(
                    item.disabled,
                    cx.listener(move |this, _, _, cx| this.toggle(index, cx)),
                );
            let trigger = match style.heading_level {
                Some(level) => div()
                    .id(("disclosure-heading", index))
                    .role(Role::Heading)
                    .aria_level(level)
                    .child(trigger)
                    .into_any_element(),
                None => trigger.into_any_element(),
            };
            let body = match style.body {
                BodyHeight::Reserved(height) => {
                    let height = px(height.max(0.));
                    div()
                        .relative()
                        .h(height * p)
                        .overflow_hidden()
                        .child(
                            div()
                                .id(("expanded-body", index))
                                .h(height)
                                .px_3()
                                .pb_3()
                                .overflow_y_scroll()
                                .child((item.body)()),
                        )
                        .into_any_element()
                }
                BodyHeight::Natural => MotionReveal::new(
                    ("expanded-body", index),
                    p,
                    div().px_3().pb_3().child((item.body)()).into_any_element(),
                )
                .into_any_element(),
            };
            cards.push(
                div().flex().flex_col().flex_shrink_0().py(gap).child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .rounded(corner)
                        .border_1()
                        .border_color(hsla(surface.border))
                        .bg(hsla(surface.surface))
                        .when(p > 0., |el| el.mx(px(6. * p)).shadow(shadows(Size::Sm, cx)))
                        .child(trigger)
                        .when(p > 0., |el| el.child(body)),
                ),
            );
        }
        let element = div()
            .id(("expanding-list", id as usize))
            .w_full()
            .when_some(reserved, |el, height| el.h(height))
            .flex()
            .flex_col()
            .when(style.escape_closes, |el| {
                el.on_key_down(cx.listener(Self::escape))
            })
            .children(cards);
        disclosure_motion::schedule(needs_frame, cx.entity_id(), window);
        element.into_any_element()
    }
}

impl Render for Disclosure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.style.variant {
            DisclosureVariant::Rising => self.render_rising(window, cx),
            _ => self.render_sections(window, cx),
        }
    }
}

pub(crate) mod document;

#[cfg(test)]
mod tests {
    use super::{BodyHeight, DisclosureStyle, DisclosureVariant, normalize, toggled};

    #[test]
    fn normalize_bounds_sorts_and_limits_one_open_styles() {
        assert_eq!(normalize(vec![3, 1, 1, 9], 4, true), [1, 3]);
        assert_eq!(normalize(vec![3, 1], 4, false), [1]);
        assert_eq!(normalize(vec![9], 4, false), Vec::<usize>::new());
    }

    #[test]
    fn toggle_replaces_in_one_open_styles_and_accumulates_in_multiple() {
        assert_eq!(toggled(&[1], 2, false), [2]);
        assert_eq!(toggled(&[1], 1, false), Vec::<usize>::new());
        assert_eq!(toggled(&[1], 0, true), [0, 1]);
        assert_eq!(toggled(&[0, 1], 0, true), [1]);
    }

    #[test]
    fn presets_map_the_former_components() {
        let accordion = DisclosureStyle::ACCORDION;
        assert_eq!(accordion.variant, DisclosureVariant::Contained);
        assert_eq!(accordion.body, BodyHeight::Natural);
        assert_eq!(accordion.heading_level, Some(3));
        assert!(!accordion.escape_closes);
        let list = DisclosureStyle::EXPANDING_LIST;
        assert_eq!(list.variant, DisclosureVariant::Rising);
        assert_eq!(list.body, BodyHeight::Reserved(100.));
        assert!(!list.multiple && list.escape_closes);
        assert_eq!(DisclosureStyle::default(), DisclosureStyle::ACCORDION);
    }
}
