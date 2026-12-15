//! `Window::text_input_focused` (#260): true while a text entry holds focus (a text input,
//! including during IME composition; a number field's typed entry; Unified typed entry on a
//! knob and an XY pad), false once focus leaves (blur, Escape, Enter).
use guiraffe_components::controls::*;
use guiraffe_gpui::{
    AnyView, Context, Entity, EntityInputHandler as _, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px,
};

struct Host(Vec<AnyView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(200.)).flex().flex_col().children(self.0.clone())
    }
}

struct Mounted {
    input: Entity<TextInputControl>,
    field: Entity<ValueControl>,
    knob: Entity<ValueControl>,
    pad: Entity<XyPadControl>,
}

fn mount(cx: &mut TestAppContext) -> (Mounted, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let input = TextInputControl::new()
            .placeholder("Name")
            .build(window, cx);
        let field = ValueControl::new()
            .style(ValueStyle::NUMBER_FIELD)
            .range(0.0, 100.0)
            .build(window, cx);
        let knob = ValueControl::new()
            .range(0.0, 100.0)
            .gesture_preset(GesturePreset::Unified)
            .build(window, cx);
        let pad = XyPadControl::new()
            .gesture_preset(GesturePreset::Unified)
            .build(window, cx);
        let views: Vec<AnyView> = vec![
            input.clone().into(),
            field.clone().into(),
            knob.clone().into(),
            pad.clone().into(),
        ];
        built = Some(Mounted {
            input,
            field,
            knob,
            pad,
        });
        Host(views)
    });
    let mounted = built.unwrap_or_else(|| unreachable!());
    vcx.run_until_parked();
    (mounted, vcx)
}

fn focused(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, _| window.text_input_focused())
}

#[guiraffe_gpui::test]
fn text_input_focus_flips_the_query(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    assert!(!focused(vcx), "nothing focused yet");
    let kit = vcx.update(|_, cx| m.input.read(cx).input().cloned());
    let Some(kit) = kit else {
        panic!("built with a window, so the kit state exists")
    };
    vcx.update(|window, cx| kit.update(cx, |s, cx| s.focus(window, cx)));
    vcx.run_until_parked();
    assert!(focused(vcx), "a focused text input");

    // An open IME composition keeps it a text entry.
    vcx.update(|window, cx| {
        kit.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "ka", None, window, cx)
        })
    });
    vcx.run_until_parked();
    assert!(
        vcx.update(|window, cx| kit.update(cx, |s, cx| s.marked_text_range(window, cx)))
            .is_some()
    );
    assert!(focused(vcx), "during IME composition");

    // Blur reads false at once, before any frame is drawn.
    vcx.update(|window, cx| {
        window.blur(cx);
        assert!(!window.text_input_focused(), "blur shows without a frame");
    });
    vcx.run_until_parked();
    assert!(!focused(vcx));
}

#[guiraffe_gpui::test]
fn number_field_typing_mode_flips_the_query(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    // The field focused but not typing is not a text entry.
    vcx.update(|window, cx| {
        window.focus(
            &guiraffe_gpui::Focusable::focus_handle(m.field.read(cx), cx),
            cx,
        )
    });
    vcx.run_until_parked();
    assert!(!focused(vcx), "a field outside typed entry");

    vcx.update(|window, cx| m.field.update(cx, |f, cx| f.begin_entry(window, cx)));
    vcx.run_until_parked();
    assert!(focused(vcx), "typed entry open");
    // Escape cancels: focus returns to the field and the query clears.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!vcx.update(|_, cx| m.field.read(cx).editing()));
    assert!(!focused(vcx), "after Escape");

    // Enter commits and leaves typing mode too.
    vcx.update(|window, cx| m.field.update(cx, |f, cx| f.begin_entry(window, cx)));
    vcx.run_until_parked();
    assert!(focused(vcx));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(!focused(vcx), "after Enter");
}

#[guiraffe_gpui::test]
fn unified_typed_entry_counts(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx);
    vcx.update(|window, cx| m.knob.update(cx, |k, cx| k.begin_entry(window, cx)));
    vcx.run_until_parked();
    assert!(focused(vcx), "a knob's Unified typed entry");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!focused(vcx));

    vcx.update(|window, cx| m.pad.update(cx, |p, cx| p.begin_entry(window, cx)));
    vcx.run_until_parked();
    assert!(focused(vcx), "an XY pad's typed entry");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!focused(vcx));
}

#[guiraffe_gpui::test]
fn a_key_handler_sees_focus_gained_in_the_same_turn(cx: &mut TestAppContext) {
    // Key dispatch draws a dirty window first, so a keystroke right after focusing (no
    // frame in between) already sees the text entry.
    let (m, vcx) = mount(cx);
    let seen = std::rc::Rc::new(std::cell::Cell::new(None));
    let _sub = vcx.update(|window, cx| {
        let seen = seen.clone();
        let sub = cx.intercept_keystrokes(move |_, window, _| {
            seen.set(Some(window.text_input_focused()));
        });
        m.field.update(cx, |f, cx| f.begin_entry(window, cx));
        assert!(
            !window.text_input_focused(),
            "no frame drawn since focusing"
        );
        sub
    });
    vcx.simulate_keystrokes("a");
    assert_eq!(seen.get(), Some(true));
}
