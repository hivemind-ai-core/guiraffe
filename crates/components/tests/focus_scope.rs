//! §12.3: a pointer click on a button keeps focus in a focused text input, and Tab inside a
//! focus scope reaches the button while one outside the scope is skipped.
use guiraffe_components::button::Button;
use guiraffe_components::kit::input::{Input, InputState};
use guiraffe_core::focus_scope;
use guiraffe_gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    Modifiers, ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, px,
};

use guiraffe_core::protocol::Source;
use std::{cell::RefCell, rc::Rc};
struct Form {
    events: Rc<RefCell<Vec<Source>>>,
    input: Entity<InputState>,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let events = self.events.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().w(px(200.)).child(Input::new(&self.input)))
            .child(
                div().debug_selector(|| "outside".into()).child(
                    Button::new("outside")
                        .inherit_focus_scope()
                        .label("Outside"),
                ),
            )
            .child(focus_scope(
                div().debug_selector(|| "inside".into()).child(
                    Button::new("inside")
                        .inherit_focus_scope()
                        .label("Inside")
                        .path("form/inside")
                        .on_activate(move |source, _, _| events.borrow_mut().push(source)),
                ),
            ))
    }
}

fn setup(
    cx: &mut TestAppContext,
) -> (
    &mut VisualTestContext,
    FocusHandle,
    Rc<RefCell<Vec<Source>>>,
) {
    cx.update(guiraffe_components::kit::init);
    let events = Rc::default();
    let (form, vcx) = cx.add_window_view(|window, cx| Form {
        events: Rc::clone(&events),
        input: cx.new(|cx| InputState::new(window, cx)),
    });
    vcx.run_until_parked();
    let handle = vcx.update(|window, cx| {
        let h = form.read(cx).input.focus_handle(cx);
        window.focus(&h, cx);
        h
    });
    vcx.run_until_parked();
    (vcx, handle, events)
}

#[guiraffe_gpui::test]
fn click_on_button_keeps_input_focus(cx: &mut TestAppContext) {
    let (vcx, input, events) = setup(cx);
    for sel in ["outside", "inside"] {
        let b = vcx.debug_bounds(sel).expect("button laid out");
        vcx.simulate_click(b.center(), Modifiers::none());
        vcx.run_until_parked();
        vcx.update(|window, _| assert!(input.is_focused(window), "click on {sel} stole focus"));
    }
    assert_eq!(*events.borrow(), [Source::Pointer]);
}

#[guiraffe_gpui::test]
fn tab_reaches_only_the_scoped_button(cx: &mut TestAppContext) {
    let (vcx, input, events) = setup(cx);
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        assert!(!input.is_focused(window), "Tab moved focus off the input");
        assert!(window.focused(cx).is_some(), "the scoped button is focused");
    });
    // dispatch_keystroke sends only key-down. GPUI commits a click on release.
    for key in ["enter", "space"] {
        let keystroke = guiraffe_gpui::Keystroke::parse(key).expect("activation key");
        vcx.simulate_event(guiraffe_gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        vcx.simulate_event(guiraffe_gpui::KeyUpEvent { keystroke });
    }
    vcx.run_until_parked();
    assert_eq!(*events.borrow(), [Source::Keyboard, Source::Keyboard]);
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.run_until_parked();
    vcx.update(|window, _| {
        assert!(
            input.is_focused(window),
            "only two tab stops (input, inside button): the outside button is skipped"
        )
    });
}
