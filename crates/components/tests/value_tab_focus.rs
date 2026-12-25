use guiraffe_components::button::Button;
use guiraffe_components::kit::Sizable as _;
use guiraffe_components::kit::base::Root;
use guiraffe_components::{
    controls::{ValueControl, ValueStyle},
    mapping::ValueMap,
};
use guiraffe_gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div,
};

struct Row {
    before: FocusHandle,
    value: Entity<ValueControl>,
    after: FocusHandle,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .child(
                Button::new("before")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Destination")
                    .track_focus(&self.before),
            )
            .child(self.value.clone())
            .child(
                Button::new("after")
                    .with_size(guiraffe_components::kit::Size::Medium)
                    .label("Remove")
                    .track_focus(&self.after),
            )
    }
}

fn mount(
    cx: &mut TestAppContext,
    style: ValueStyle,
    opt_in: bool,
) -> (
    &mut VisualTestContext,
    Entity<ValueControl>,
    FocusHandle,
    FocusHandle,
) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let builder = ValueControl::new()
            .style(style)
            .mapping(ValueMap::new(0.0, 100.0).step(1.0))
            .value(50.0);
        let builder = if opt_in {
            builder.tab_stop(true)
        } else {
            builder
        };
        let value = builder.build(window, cx);
        let before = cx.focus_handle().tab_stop(true);
        let after = cx.focus_handle().tab_stop(true);
        let row = cx.new(|_| Row {
            before: before.clone(),
            value: value.clone(),
            after: after.clone(),
        });
        parts = Some((value, before, after));
        Root::new(row, window, cx)
    });
    vcx.run_until_parked();
    let (value, before, after) = parts.expect("mounted row");
    vcx.update(|window, cx| before.focus(window, cx));
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| before.is_focused(window)));
    (vcx, value, before, after)
}

#[guiraffe_gpui::test]
fn opted_in_dial_and_field_join_tab_order_and_edit_with_arrows(cx: &mut TestAppContext) {
    for style in [ValueStyle::KNOB, ValueStyle::NUMBER_FIELD] {
        let (vcx, value, _, after) = mount(cx, style, true);
        let focus = vcx.update(|_, cx| value.read(cx).focus_handle(cx));
        vcx.simulate_keystrokes("tab");
        assert!(vcx.update(|window, _| focus.is_focused(window)));
        vcx.simulate_keystrokes("up");
        assert_eq!(vcx.update(|_, cx| value.read(cx).value()), 51.0);
        vcx.simulate_keystrokes("tab");
        assert!(vcx.update(|window, _| after.is_focused(window)));
        vcx.simulate_keystrokes("shift-tab");
        assert!(vcx.update(|window, _| focus.is_focused(window)));
    }
}

#[guiraffe_gpui::test]
fn legacy_dial_and_field_skip_tab_but_keep_keyboard_editing_when_focused(cx: &mut TestAppContext) {
    for style in [ValueStyle::KNOB, ValueStyle::NUMBER_FIELD] {
        let (vcx, value, before, after) = mount(cx, style, false);
        vcx.simulate_keystrokes("tab");
        assert!(vcx.update(|window, _| after.is_focused(window)));
        vcx.simulate_keystrokes("shift-tab");
        assert!(vcx.update(|window, _| before.is_focused(window)));

        vcx.update(|window, cx| value.read(cx).focus_handle(cx).focus(window, cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes("up");
        assert_eq!(vcx.update(|_, cx| value.read(cx).value()), 51.0);
    }
}
