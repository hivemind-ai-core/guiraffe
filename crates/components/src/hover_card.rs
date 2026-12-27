//! [`HoverCard`]: a surface shown while the pointer rests on its trigger.
use crate::styled::ThemeStyled as _;
use gpui::{
    Anchor, AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement, RenderOnce, StatefulInteractiveElement as _, StyleRefinement, Styled, Task,
    Window, div, prelude::FluentBuilder as _,
};
use guiraffe_core::root::Popup;
use guiraffe_gpui::{StyledExt as _, v_flex};
use std::rc::Rc;
use std::time::Duration;

type ContentBuilder =
    Box<dyn FnOnce(&mut HoverCardState, &mut Window, &mut Context<HoverCardState>) -> AnyElement>;
type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// How a [`HoverCard`] is placed, timed and drawn.
#[derive(Clone, Debug)]
pub struct HoverCardProps {
    /// The card's own edge that meets the trigger: `TopCenter` opens below it, centred.
    pub anchor: Anchor,
    /// How long the pointer rests on the trigger before the card shows.
    pub open_delay: Duration,
    /// How long the card stays after the pointer leaves both it and the trigger.
    pub close_delay: Duration,
    /// Draw the surface: background, border, shadow and padding.
    pub appearance: bool,
    /// Control the open state. The host updates it from [`HoverCard::on_open_change`],
    /// which still reports what the pointer asks for, after the delays.
    pub open: Option<bool>,
}

impl Default for HoverCardProps {
    fn default() -> Self {
        Self {
            anchor: Anchor::TopCenter,
            open_delay: Duration::from_millis(600),
            close_delay: Duration::from_millis(300),
            appearance: true,
            open: None,
        }
    }
}

/// Content shown while the pointer rests on a trigger, or on the content itself.
#[derive(IntoElement)]
pub struct HoverCard {
    id: ElementId,
    props: HoverCardProps,
    style: StyleRefinement,
    trigger_style: StyleRefinement,
    trigger: Option<AnyElement>,
    content: Option<ContentBuilder>,
    children: Vec<AnyElement>,
    on_open_change: Option<OpenChangeHandler>,
}

impl HoverCard {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            props: HoverCardProps::default(),
            style: StyleRefinement::default(),
            trigger_style: StyleRefinement::default(),
            trigger: None,
            content: None,
            children: Vec::new(),
            on_open_change: None,
        }
    }

    /// Replace every prop at once.
    pub fn props(mut self, props: HoverCardProps) -> Self {
        self.props = props;
        self
    }

    /// See [`HoverCardProps::anchor`].
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.props.anchor = anchor.into();
        self
    }

    /// The element the pointer rests on.
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    /// Style the trigger's container: the element its parent lays out and the card is
    /// anchored to. `w_full` or `flex_1` go here for the trigger to fill its slot.
    pub fn trigger_style(mut self, style: StyleRefinement) -> Self {
        self.trigger_style = style;
        self
    }

    /// Build the content while open, before any children. It runs on every draw, so create
    /// entities outside it.
    pub fn content<E: IntoElement>(
        mut self,
        content: impl FnOnce(&mut HoverCardState, &mut Window, &mut Context<HoverCardState>) -> E
        + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |state, window, cx| {
            content(state, window, cx).into_any_element()
        }));
        self
    }

    /// See [`HoverCardProps::open_delay`].
    pub fn open_delay(mut self, duration: Duration) -> Self {
        self.props.open_delay = duration;
        self
    }

    /// See [`HoverCardProps::close_delay`].
    pub fn close_delay(mut self, duration: Duration) -> Self {
        self.props.close_delay = duration;
        self
    }

    /// See [`HoverCardProps::appearance`].
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.props.appearance = appearance;
        self
    }

    /// See [`HoverCardProps::open`].
    pub fn open(mut self, open: bool) -> Self {
        self.props.open = Some(open);
        self
    }

    /// Called with the new open state when the pointer shows or hides the card.
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }
}

/// Styles the surface.
impl Styled for HoverCard {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for HoverCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// State exposed to a [`HoverCard::content`] builder.
pub struct HoverCardState {
    open: bool,
    open_delay: Duration,
    close_delay: Duration,
    on_open_change: Option<OpenChangeHandler>,
    open_task: Option<Task<()>>,
    close_task: Option<Task<()>>,
    epoch: usize,
    is_hovering_trigger: bool,
    is_hovering_content: bool,
}

impl HoverCardState {
    fn new(props: &HoverCardProps) -> Self {
        Self {
            open: false,
            open_delay: props.open_delay,
            close_delay: props.close_delay,
            on_open_change: None,
            open_task: None,
            close_task: None,
            epoch: 0,
            is_hovering_trigger: false,
            is_hovering_content: false,
        }
    }

    /// Whether the card is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    fn sync(&mut self, props: &HoverCardProps, on_open_change: Option<OpenChangeHandler>) {
        self.open_delay = props.open_delay;
        self.close_delay = props.close_delay;
        self.on_open_change = on_open_change;
        if let Some(open) = props.open {
            self.open = open;
        }
    }

    fn schedule_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_tasks();
        let epoch = self.next_epoch();
        let delay = self.open_delay;
        self.open_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |state, window, cx| {
                if state.epoch == epoch {
                    state.set_open(true, window, cx);
                }
            });
        }));
    }

    fn schedule_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_tasks();
        let epoch = self.next_epoch();
        let delay = self.close_delay;
        self.close_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |state, window, cx| {
                if state.epoch == epoch && !state.is_hovering_trigger && !state.is_hovering_content
                {
                    state.set_open(false, window, cx);
                }
            });
        }));
    }

    fn cancel_tasks(&mut self) {
        self.epoch += 1;
        self.open_task = None;
        self.close_task = None;
    }

    fn next_epoch(&mut self) -> usize {
        self.epoch += 1;
        self.epoch
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }

        self.open = open;
        cx.notify();
        // The change is announced from here rather than from the element,
        // because the delay timers outlive the `HoverCard` that carried the
        // handler: by the time the state flips, that element is long gone.
        if let Some(on_open_change) = self.on_open_change.clone() {
            on_open_change(&open, window, cx);
        }
    }

    fn on_trigger_hover(&mut self, hovering: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_hovering_trigger = hovering;
        if hovering {
            self.schedule_open(window, cx);
        } else if !self.is_hovering_content {
            self.schedule_close(window, cx);
        }
    }

    fn on_content_hover(&mut self, hovering: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_hovering_content = hovering;
        if hovering {
            self.cancel_tasks();
        } else if !self.is_hovering_trigger {
            self.schedule_close(window, cx);
        }
    }
}

impl RenderOnce for HoverCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(trigger) = self.trigger else {
            return div().id("empty").into_any_element();
        };
        let props = self.props;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| HoverCardState::new(&props));
        let current = state.read(cx);
        let same_handler = match (&current.on_open_change, &self.on_open_change) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_handler
            || props.open_delay != current.open_delay
            || props.close_delay != current.close_delay
            || props.open.is_some_and(|open| open != current.open)
        {
            state.update(cx, |state, _| state.sync(&props, self.on_open_change));
        }
        let popup = Popup::new(
            self.id,
            div().id("trigger").child(trigger).on_hover(
                window.listener_for(&state, |state, hovered, window, cx| {
                    state.on_trigger_hover(*hovered, window, cx)
                }),
            ),
        )
        .refine_style(&self.trigger_style)
        .anchor(props.anchor);
        if !state.read(cx).is_open() {
            return popup.into_any_element();
        }

        let surface = v_flex()
            .id("content")
            .occlude()
            .tab_group()
            .when(props.appearance, |this| this.popover_style(cx).p_3())
            .map(|this| match props.anchor {
                Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => this.bottom_1(),
                _ => this.top_1(),
            })
            .overflow_hidden()
            .when_some(self.content, |this, content| {
                this.child(state.update(cx, |state, cx| content(state, window, cx)))
            })
            .children(self.children)
            .refine_style(&self.style)
            .on_hover(window.listener_for(&state, |state, hovered, window, cx| {
                state.on_content_hover(*hovered, window, cx)
            }));
        popup.content(surface).into_any_element()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use super::*;
    use crate::button::Button;
    use gpui::{Context, Render, TestAppContext, point, px};
    use guiraffe_core::props::Sizable as _;
    use guiraffe_gpui::h_flex;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Harness {
        open_changes: Rc<RefCell<Vec<bool>>>,
        open: Option<bool>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let delay = Duration::from_millis(100);
            let open_changes = self.open_changes.clone();
            HoverCard::new("hover-card")
                .appearance(false)
                .when_some(self.open, |card, open| card.open(open))
                .open_delay(delay)
                .close_delay(delay)
                .on_open_change(move |open, _, _| open_changes.borrow_mut().push(*open))
                .trigger(
                    div()
                        .debug_selector(|| "hover-card-trigger".into())
                        .size(px(20.)),
                )
                .content(|_, _, _| {
                    div()
                        .debug_selector(|| "hover-card-content".into())
                        .size(px(10.))
                })
        }
    }

    #[gpui::test]
    fn public_hover_card_owns_delayed_open_and_close(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let delay = Duration::from_millis(100);
        let (_, cx) = cx.add_window_view(|_, _| Harness::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_mouse_move(point(px(10.), px(10.)), None, gpui::Modifiers::default());
        cx.executor().advance_clock(delay);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("hover-card-content").is_some());

        cx.simulate_mouse_move(point(px(100.), px(100.)), None, gpui::Modifiers::default());
        cx.executor().advance_clock(delay);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("hover-card-content").is_none());
    }

    #[gpui::test]
    fn public_hover_card_reports_each_open_change(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let delay = Duration::from_millis(100);
        let open_changes = Rc::new(RefCell::new(Vec::new()));
        let (_, cx) = cx.add_window_view({
            let open_changes = open_changes.clone();
            move |_, _| Harness {
                open_changes,
                ..Default::default()
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_mouse_move(point(px(10.), px(10.)), None, gpui::Modifiers::default());
        assert_eq!(*open_changes.borrow(), Vec::<bool>::new());

        cx.executor().advance_clock(delay);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(*open_changes.borrow(), vec![true]);

        cx.simulate_mouse_move(point(px(100.), px(100.)), None, gpui::Modifiers::default());
        cx.executor().advance_clock(delay);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(*open_changes.borrow(), vec![true, false]);
    }

    /// A controlled card stays as its host sets it, and reports what the pointer asks for.
    #[gpui::test]
    fn a_controlled_card_follows_its_host(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let delay = Duration::from_millis(100);
        let changes = Rc::new(RefCell::new(Vec::new()));
        let (view, cx) = cx.add_window_view({
            let open_changes = changes.clone();
            move |_, _| Harness {
                open_changes,
                open: Some(false),
            }
        });
        let shown = |cx: &mut gpui::VisualTestContext| {
            cx.update(crate::test_redraw);
            cx.update(crate::test_redraw);
            cx.debug_bounds("hover-card-content").is_some()
        };
        assert!(!shown(cx));
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, gpui::Modifiers::default());
        cx.executor().advance_clock(delay);
        cx.run_until_parked();
        assert_eq!(*changes.borrow(), [true]);
        assert!(!shown(cx), "the host has not opened it");
        view.update(cx, |view, cx| {
            view.open = Some(true);
            cx.notify();
        });
        assert!(shown(cx));
    }

    struct TriggerStyleHarness {
        styled: bool,
    }

    impl Render for TriggerStyleHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Keep the trigger clear of the popup's window margin so the
            // content position reflects only the trigger container's bounds.
            div().size_full().child(
                h_flex()
                    .absolute()
                    .left(px(100.))
                    .top(px(100.))
                    .w(px(200.))
                    .child(
                        HoverCard::new("trigger-style-hover-card")
                            .appearance(false)
                            .open_delay(Duration::ZERO)
                            .anchor(Anchor::TopRight)
                            .when(self.styled, |this| {
                                this.trigger_style(StyleRefinement::default().w_full())
                            })
                            .trigger(
                                Button::new("styled-trigger")
                                    .with_size(guiraffe_core::props::Size::Medium)
                                    .w(px(40.))
                                    .h(px(40.)),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "styled-content".into())
                                    .size(px(20.)),
                            ),
                    ),
            )
        }
    }

    /// `trigger_style` styles the container the parent lays out and the card
    /// is anchored to. Applied to anything nested inside it, `w_full` would
    /// resolve against a container that only wraps its content.
    #[gpui::test]
    fn trigger_style_is_applied_to_the_trigger_container(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|_, _| TriggerStyleHarness { styled: false });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_move(point(px(110.), px(110.)), None, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        // Unstyled: the container wraps the 40px trigger, so the content's right
        // edge meets the trigger's right edge at 140px.
        assert_eq!(
            cx.debug_bounds("styled-content").unwrap().top_right().x,
            px(140.)
        );

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.styled = true;
                cx.notify();
            });
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        // `w_full` stretches the container across the 200px row, and the card
        // follows the container's right edge at 300px.
        assert_eq!(
            cx.debug_bounds("styled-content").unwrap().top_right().x,
            px(300.)
        );
    }
}
