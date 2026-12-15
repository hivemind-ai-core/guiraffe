//! Strip (#248): keyboard stepping follows the layout (Left/Right in a row, Up/Down in a
//! column, around a ring), skipping disabled items.
use guiraffe_components::{Orientation, Ring, Strip, StripItem, StripLayout};
use guiraffe_gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px,
};

struct Root {
    layout: StripLayout,
    focus: Vec<FocusHandle>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Strip::new("strip").layout(self.layout).items(
                self.focus.iter().enumerate().map(|(i, f)| {
                    StripItem::new(format!("Item {i}"), {
                        div().id(("item", i)).track_focus(f).w(px(20.)).h(px(20.))
                    })
                    .focus(f.clone())
                    .disabled(i == 2)
                }),
            ))
    }
}

fn mount(cx: &mut TestAppContext, layout: StripLayout) -> (Vec<FocusHandle>, VisualTestContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, cx| Root {
        layout,
        focus: (0..4).map(|_| cx.focus_handle()).collect(),
    });
    let mut vcx = vcx.clone();
    let focus = vcx.update(|window, cx| {
        let root = window
            .root::<Root>()
            .flatten()
            .map(|r| r.read(cx).focus.clone())
            .unwrap_or_default();
        if let Some(first) = root.first() {
            window.focus(first, cx);
        }
        root
    });
    vcx.run_until_parked();
    (focus, vcx)
}

fn focused(focus: &[FocusHandle], vcx: &mut VisualTestContext) -> Option<usize> {
    vcx.update(|window, _| focus.iter().position(|f| f.is_focused(window)))
}

#[guiraffe_gpui::test]
fn a_column_steps_with_up_and_down(cx: &mut TestAppContext) {
    let (focus, mut vcx) = mount(cx, StripLayout::Line(Orientation::Vertical));
    assert_eq!(focused(&focus, &mut vcx), Some(0));
    vcx.simulate_keystrokes("right");
    assert_eq!(
        focused(&focus, &mut vcx),
        Some(0),
        "the cross axis is the item's"
    );
    vcx.simulate_keystrokes("down");
    assert_eq!(focused(&focus, &mut vcx), Some(1));
    vcx.simulate_keystrokes("down");
    assert_eq!(
        focused(&focus, &mut vcx),
        Some(3),
        "disabled item 2 is skipped"
    );
    vcx.simulate_keystrokes("down");
    assert_eq!(focused(&focus, &mut vcx), Some(3), "a line doesn't wrap");
    vcx.simulate_keystrokes("home");
    assert_eq!(focused(&focus, &mut vcx), Some(0));
}

#[guiraffe_gpui::test]
fn a_row_steps_with_left_and_right(cx: &mut TestAppContext) {
    let (focus, mut vcx) = mount(cx, StripLayout::Line(Orientation::Horizontal));
    vcx.simulate_keystrokes("down");
    assert_eq!(focused(&focus, &mut vcx), Some(0));
    vcx.simulate_keystrokes("right");
    assert_eq!(focused(&focus, &mut vcx), Some(1));
    vcx.simulate_keystrokes("end left");
    assert_eq!(focused(&focus, &mut vcx), Some(1));
}

#[guiraffe_gpui::test]
fn a_ring_steps_around_and_wraps(cx: &mut TestAppContext) {
    let (focus, mut vcx) = mount(cx, StripLayout::Ring(Ring::FULL));
    vcx.simulate_keystrokes("left");
    assert_eq!(
        focused(&focus, &mut vcx),
        Some(3),
        "previous wraps to the last"
    );
    vcx.simulate_keystrokes("down");
    assert_eq!(
        focused(&focus, &mut vcx),
        Some(0),
        "next wraps to the first"
    );
    vcx.simulate_keystrokes("up");
    assert_eq!(focused(&focus, &mut vcx), Some(3));
}
