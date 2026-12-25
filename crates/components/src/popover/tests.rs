use super::{dropdown::DROPDOWN_ENTER_DURATION, *};
use crate::button::Button;
use crate::kit::{Sizable as _, base::GlobalState, h_flex};
use gpui::{AppContext as _, Bounds, Render, point, size};
use std::cell::RefCell;

/// Popover state lives in element state, which is collected as soon as it
/// stops being rendered — a trigger scrolled out of a virtual list, a panel
/// closed with its menu open. A registration that outlived it would leave
/// the application believing a popup is open for the rest of the session.
#[gpui::test]
fn a_state_dropped_while_open_closes_the_deferred_context(cx: &mut gpui::TestAppContext) {
    let state = cx.update(|cx| {
        GlobalState::init(cx);
        let state = cx.new(|cx| PopoverState::new(false, cx));
        state.update(cx, |state, cx| state.set_open(true, cx));
        assert!(GlobalState::is_in_deferred_context(cx));
        state
    });

    cx.update(|_| drop(state));
    cx.update(|cx| assert!(!GlobalState::is_in_deferred_context(cx)));
}

#[gpui::test]
fn open_state_registers_and_unregisters_deferred_context(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        GlobalState::init(cx);
        let state = cx.new(|cx| PopoverState::new(false, cx));

        state.update(cx, |state, cx| state.set_open(true, cx));
        assert!(state.read(cx).is_open());
        assert!(GlobalState::is_in_deferred_context(cx));

        state.update(cx, |state, cx| state.set_open(false, cx));
        assert!(!state.read(cx).is_open());
        assert!(!GlobalState::is_in_deferred_context(cx));
    });
}

struct PopoverHarness {
    changes: Rc<RefCell<Vec<bool>>>,
    default_open: bool,
}

struct KeyboardPopoverHarness {
    trigger_focus: FocusHandle,
}

impl Render for KeyboardPopoverHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Popover::new("keyboard-popover")
            .trigger(
                crate::button::ButtonFrame::new("keyboard-trigger")
                    .track_focus(&self.trigger_focus)
                    .child("Open"),
            )
            .content(|_, _, _| {
                div()
                    .debug_selector(|| "keyboard-popover-content".into())
                    .size(px(40.))
            })
    }
}

impl Render for PopoverHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let changes = self.changes.clone();
        Popover::new("base-popover")
            .default_open(self.default_open)
            .trigger(Button::new("trigger").label("Open"))
            .content(|_, _, _| {
                div()
                    .debug_selector(|| "base-popover-content".into())
                    .size(px(40.))
            })
            .on_open_change(move |open, _, _| changes.borrow_mut().push(*open))
    }
}

#[gpui::test]
fn unstyled_popover_owns_pointer_open_and_outside_dismiss(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_, cx) = cx.add_window_view({
        let changes = changes.clone();
        move |_, _| PopoverHarness {
            changes,
            default_open: false,
        }
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| assert!(window.focused(cx).is_none(), "nothing has focus yet"));

    cx.simulate_click(point(px(20.), px(10.)), Default::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("base-popover-content").is_some());
    cx.update(|window, cx| assert!(window.focused(cx).is_some(), "the popover takes focus"));

    cx.simulate_click(point(px(300.), px(300.)), Default::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("base-popover-content").is_none());
    assert_eq!(&*changes.borrow(), &[true, false]);
    // Nothing had focus when the popover opened, so nothing has it now, not the closed
    // popover's own handle.
    cx.update(|window, cx| {
        assert!(
            window.focused(cx).is_none(),
            "focus stays on {:?}",
            window.focused(cx)
        )
    });
}

#[gpui::test]
fn default_open_renders_content_without_activation(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (_, cx) = cx.add_window_view(|_, _| PopoverHarness {
        changes: Rc::new(RefCell::new(Vec::new())),
        default_open: true,
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("base-popover-content").is_some());
}

/// A trigger that keeps "open" and "selected" apart, the way a downstream
/// sidebar row does: it is selected when it is the current view, and open
/// only while its popover is showing.
#[derive(IntoElement)]
struct RecordingTrigger {
    calls: Rc<RefCell<Vec<(&'static str, bool)>>>,
    selected: bool,
    open: bool,
}

impl Selectable for RecordingTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.calls.borrow_mut().push(("selected", selected));
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(mut self, open: bool) -> Self {
        self.calls.borrow_mut().push(("open", open));
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl RenderOnce for RecordingTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().size(px(40.)).child("Open")
    }
}

struct RecordingTriggerHarness {
    calls: Rc<RefCell<Vec<(&'static str, bool)>>>,
}

impl Render for RecordingTriggerHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Popover::new("recording-popover")
            .trigger(RecordingTrigger {
                calls: self.calls.clone(),
                selected: false,
                open: false,
            })
            .content(|_, _, _| div().size(px(40.)))
    }
}

#[gpui::test]
fn an_open_popover_tells_its_trigger_it_is_open_not_selected(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let (_, cx) = cx.add_window_view({
        let calls = calls.clone();
        move |_, _| RecordingTriggerHarness { calls }
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    calls.borrow_mut().clear();

    cx.simulate_click(point(px(20.), px(10.)), Default::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let calls = calls.borrow();
    assert!(
        calls.contains(&("open", true)),
        "an open popover marks its trigger open, got {calls:?}"
    );
    assert!(
        !calls.iter().any(|(name, _)| *name == "selected"),
        "opening must not touch the trigger's own selection, got {calls:?}"
    );
}

#[gpui::test]
fn keyboard_activation_opens_the_popover(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| KeyboardPopoverHarness {
        trigger_focus: cx.focus_handle(),
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    cx.update(|window, cx| {
        let focus = view.read(cx).trigger_focus.clone();
        focus.focus(window, cx);
    });
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("keyboard-popover-content").is_some());
}

struct AnchorHarness {
    anchor: Anchor,
    offset: Option<Pixels>,
    origin: Point<Pixels>,
    arrow: bool,
}

impl Render for AnchorHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .absolute()
                .left(self.origin.x)
                .top(self.origin.y)
                .child(
                    Popover::new("positioned-popover")
                        .default_open(true)
                        .appearance(false)
                        .arrow(self.arrow)
                        .anchor(self.anchor)
                        .when_some(self.offset, |this, gap| this.offset(gap))
                        .trigger(
                            Button::new("positioned-trigger")
                                .with_size(crate::kit::Size::Medium)
                                .w(px(40.))
                                .h(px(40.)),
                        )
                        .child(
                            div()
                                .debug_selector(|| "positioned-content".into())
                                .size(px(60.)),
                        ),
                ),
        )
    }
}

#[gpui::test]
fn anchor_and_offset_position_the_surface_on_each_trigger_edge(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (view, window) = cx.add_window_view(|_, _| AnchorHarness {
        anchor: Anchor::TopLeft,
        offset: None,
        origin: point(px(200.), px(200.)),
        arrow: false,
    });
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    // Legacy TopLeft means below the trigger, including the default 0.25rem gap.
    let legacy = window.debug_bounds("positioned-content").unwrap();
    assert_eq!(legacy.left(), px(200.));
    assert_eq!(legacy.top(), px(244.));

    for (side, x, y) in [
        (Anchor::BottomLeft, 200., 128.),
        (Anchor::BottomCenter, 190., 128.),
        (Anchor::BottomRight, 180., 128.),
        (Anchor::TopLeft, 200., 252.),
        (Anchor::TopCenter, 190., 252.),
        (Anchor::TopRight, 180., 252.),
        (Anchor::RightCenter, 128., 190.),
        (Anchor::LeftCenter, 252., 190.),
    ] {
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.anchor = side;
                view.offset = Some(px(12.));
                cx.notify();
            });
            crate::kit::test_redraw(window, cx);
        });
        assert_eq!(
            window.debug_bounds("positioned-content").unwrap().origin,
            point(px(x), px(y)),
            "{side:?}"
        );
    }
    // Current-frame trigger bounds must be used after the owner moves.
    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.origin = point(px(260.), px(240.));
            cx.notify();
        });
        crate::kit::test_redraw(window, cx);
    });
    assert_eq!(
        window.debug_bounds("positioned-content").unwrap().origin,
        point(px(312.), px(230.))
    );
}

struct TriggerStyleHarness {
    styled: bool,
}

impl Render for TriggerStyleHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Keep the trigger clear of the popup's window margin so the
        // content origin reflects only the trigger container's bounds.
        div().size_full().child(
            h_flex()
                .absolute()
                .left(px(100.))
                .top(px(100.))
                .w(px(200.))
                .child(
                    Popover::new("trigger-style-popover")
                        .default_open(true)
                        .appearance(false)
                        .offset(px(0.))
                        .anchor(Anchor::TopRight)
                        .when(self.styled, |this| {
                            this.trigger_style(StyleRefinement::default().w_full())
                        })
                        .trigger(
                            Button::new("styled-trigger")
                                .with_size(crate::kit::Size::Medium)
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

/// `trigger_style` styles the container the parent lays out and the popup
/// is anchored to. Applied to anything nested inside it, `w_full` would
/// resolve against a container that only wraps its content.
#[gpui::test]
fn trigger_style_is_applied_to_the_trigger_container(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (view, window) = cx.add_window_view(|_, _| TriggerStyleHarness { styled: false });
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    // Unstyled: the container wraps the 40px trigger, so the content's right
    // edge meets the trigger's right edge at 140px.
    assert_eq!(
        window.debug_bounds("styled-content").unwrap().origin,
        point(px(120.), px(140.))
    );

    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.styled = true;
            cx.notify();
        });
        crate::kit::test_redraw(window, cx);
    });
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    // `w_full` stretches the container across the 200px row, and the popup
    // follows the container's right edge at 300px.
    assert_eq!(
        window.debug_bounds("styled-content").unwrap().origin,
        point(px(280.), px(140.))
    );
}

#[gpui::test]
fn arrow_reserves_space_without_changing_anchor_alignment(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (view, window) = cx.add_window_view(|_, _| AnchorHarness {
        anchor: Anchor::TopLeft,
        offset: Some(px(12.)),
        origin: point(px(200.), px(8.)),
        arrow: true,
    });
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    // Bottom edge 48 + tip gap 12 + arrow depth 6.
    assert_eq!(
        window.debug_bounds("positioned-content").unwrap().origin,
        point(px(200.), px(66.))
    );
    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.anchor = Anchor::TopRight;
            view.arrow = false;
            cx.notify();
        });
        crate::kit::test_redraw(window, cx);
    });
    assert_eq!(
        window.debug_bounds("positioned-content").unwrap().origin,
        point(px(180.), px(60.))
    );
}

#[gpui::test]
fn anchor_does_not_flip_when_offset_or_arrow_is_enabled(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let (_, window) = cx.add_window_view(|_, _| AnchorHarness {
        anchor: Anchor::BottomCenter,
        offset: Some(px(12.)),
        origin: point(px(200.), px(8.)),
        arrow: true,
    });
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    // Clamp to the window margin instead of flipping below the trigger.
    assert_eq!(
        window.debug_bounds("positioned-content").unwrap().top(),
        px(8.)
    );
}

struct Harness {
    open: bool,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().when(self.open, |this| {
            this.child(dropdown_popup(
                "dropdown",
                Bounds::new(point(px(0.), px(100.)), size(px(120.), px(30.))),
                div().debug_selector(|| "surface".into()).size(px(50.)),
                cx,
            ))
        })
    }
}

/// A dropdown that reused one animation key across opens would play its
/// enter motion the first time and then appear already settled on every
/// open after that. That is invisible in any single frame and easy to
/// reintroduce by giving the animation a constant id, so it is pinned here.
#[gpui::test]
fn the_enter_motion_starts_over_every_time_the_dropdown_opens(cx: &mut gpui::TestAppContext) {
    cx.update(crate::kit::init);
    let executor = cx.executor();
    let (view, window) = cx.add_window_view(|_, _| Harness { open: true });

    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    let opening = window.debug_bounds("surface").unwrap().origin;

    // The animation runs on the test clock, so settling is stepped.
    executor.advance_clock(DROPDOWN_ENTER_DURATION * 4);
    window.update(|window, cx| crate::kit::test_redraw(window, cx));
    let settled = window.debug_bounds("surface").unwrap().origin;

    assert!(
        opening.y < settled.y,
        "the surface should slide down into place, from {opening:?} to {settled:?}",
    );

    for open in [false, true] {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open = open;
                cx.notify();
            });
            crate::kit::test_redraw(window, cx);
        });
    }

    let reopening = window.debug_bounds("surface").unwrap().origin;
    assert!(
        reopening.y < settled.y,
        "reopening should start the motion over at {opening:?} rather than showing a \
         settled surface, but the first frame was already at {reopening:?}",
    );
}
