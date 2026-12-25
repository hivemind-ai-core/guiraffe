//! Issue 279: a popover treats presses inside the overlays opened from it (a dropdown menu and
//! its submenu, a Select list, a nested popover) as inside. A press outside the whole stack
//! closes it all; Escape closes one level at a time, and focus returns per issue 276.
use guiraffe_components::kit::Sizable as _;
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::button::Button;
use guiraffe_components::kit::{
    menu::{DropdownMenu, PopupMenuItem},
    popover::Popover,
    select::{Select, SelectState},
};
use guiraffe_gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, TestAppContext, TestSupportExt, VisualTestContext, Window, div, point, px,
    test::TestWindowExt,
};

type Log = Rc<RefCell<Vec<&'static str>>>;

struct LinkEditor {
    select: Entity<SelectState<Vec<&'static str>>>,
    trigger: FocusHandle,
    log: Log,
}

impl Render for LinkEditor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        let select = self.select.clone();
        div()
            .size_full()
            .child(
                Popover::new("link")
                    .trigger(
                        Button::new("link-trigger")
                            .with_size(guiraffe_components::kit::Size::Medium)
                            .label("Link")
                            .track_focus(&self.trigger),
                    )
                    .content(move |_, _, _| {
                        let log = log.clone();
                        div()
                            .id("link-content")
                            .test_support()
                            .w(px(220.))
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .id("response")
                                    .test_support()
                                    .w(px(160.))
                                    .child(Select::new(&select).w(px(160.))),
                            )
                            .child(
                                Popover::new("inner")
                                    .trigger(
                                        Button::new("inner-trigger")
                                            .with_size(guiraffe_components::kit::Size::Medium)
                                            .label("Inner"),
                                    )
                                    .content(|_, _, _| {
                                        div()
                                            .id("inner-content")
                                            .test_support()
                                            .w(px(120.))
                                            .h(px(40.))
                                            .child("Inner")
                                    }),
                            )
                            .child(
                                Button::new("via")
                                    .with_size(guiraffe_components::kit::Size::Medium)
                                    .label("Via")
                                    .dropdown_menu(move |menu, window, cx| {
                                        let env = log.clone();
                                        let random = log.clone();
                                        menu.item(
                                            PopupMenuItem::new("Env").on_click(move |_, _, _| {
                                                env.borrow_mut().push("Env")
                                            }),
                                        )
                                        .submenu(
                                            "More",
                                            window,
                                            cx,
                                            move |menu, _, _| {
                                                let random = random.clone();
                                                menu.item(PopupMenuItem::new("Random").on_click(
                                                    move |_, _, _| {
                                                        random.borrow_mut().push("Random")
                                                    },
                                                ))
                                            },
                                        )
                                    }),
                            )
                    }),
            )
            // Far from everything: a press here is outside the whole stack.
            .child(
                div()
                    .id("outside")
                    .test_support()
                    .absolute()
                    .top(px(560.))
                    .left(px(560.))
                    .w(px(30.))
                    .h(px(30.)),
            )
    }
}

fn mount(cx: &mut TestAppContext) -> (&mut VisualTestContext, Log, FocusHandle) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let log = Log::default();
    let mut trigger = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let select = cx.new(|cx| {
            SelectState::new(
                vec![
                    "Linear", "Exp", "Log", "Sine", "Square", "Ramp", "Step", "Random",
                ],
                None,
                window,
                cx,
            )
        });
        let handle = cx.focus_handle();
        trigger = Some(handle.clone());
        LinkEditor {
            select,
            trigger: handle,
            log: log.clone(),
        }
    });
    let trigger = trigger.unwrap_or_else(|| panic!("mounted"));
    vcx.update(|window, cx| window.render_frame(cx));
    (vcx, log, trigger)
}

fn open(vcx: &mut VisualTestContext, id: &'static str) -> bool {
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    vcx.update(|window, cx| window.click(id, cx));
    vcx.run_until_parked();
}

fn open_editor(vcx: &mut VisualTestContext) {
    click(vcx, "link-trigger");
    assert!(open(vcx, "link-content"), "the popover opens");
}

#[guiraffe_gpui::test]
fn picking_from_a_dropdown_and_its_submenu_keeps_the_popover_open(cx: &mut TestAppContext) {
    let (vcx, log, _) = mount(cx);
    open_editor(vcx);
    click(vcx, "via");
    assert!(open(vcx, "popup-menu"), "the dropdown opens");
    // Env (item 0) lies outside the popover's bounds.
    vcx.update(|window, cx| {
        let content = window.find("link-content").bounds();
        let env = window.within("popup-menu").find(0usize).bounds();
        assert!(!content.contains(&env.center()), "{env:?} {content:?}");
        window.within("popup-menu").click(0usize, cx);
    });
    vcx.run_until_parked();
    assert_eq!(*log.borrow(), vec!["Env"]);
    assert!(
        open(vcx, "link-content"),
        "picking an option keeps the popover"
    );
    assert!(!open(vcx, "popup-menu"), "the pick closes the menu");

    // The submenu: hover More (item 1), then pick Random from it.
    click(vcx, "via");
    vcx.update(|window, cx| {
        window.within("popup-menu").hover(1usize, cx);
        window.render_frame(cx);
    });
    vcx.run_until_parked();
    let menus = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all("popup-menu").len()
    });
    assert_eq!(menus, 2, "the submenu is open beside the menu");
    vcx.update(|window, cx| {
        let random = window
            .find_all("popup-menu")
            .into_iter()
            .map(|menu| menu.bounds())
            .max_by(|a, b| f32::from(a.origin.x).total_cmp(&f32::from(b.origin.x)))
            .unwrap_or_else(|| panic!("submenu"));
        // Its first item, a little inside its top-left corner.
        let at = random.origin + point(px(24.), px(14.));
        let content = window.find("link-content").bounds();
        assert!(!content.contains(&at), "{at:?} {content:?}");
        window.drag(at, at, cx);
    });
    vcx.run_until_parked();
    assert_eq!(*log.borrow(), vec!["Env", "Random"]);
    assert!(
        open(vcx, "link-content"),
        "a submenu pick keeps the popover"
    );
}

#[guiraffe_gpui::test]
fn picking_from_a_select_and_using_a_nested_popover_keeps_the_popover_open(
    cx: &mut TestAppContext,
) {
    let (vcx, _, _) = mount(cx);
    open_editor(vcx);
    vcx.update(|window, cx| window.click("input", cx));
    vcx.run_until_parked();
    // The Select list is the overlay opened from the popover (depth 1).
    let list = vcx.update(|window, cx| {
        window.render_frame(cx);
        guiraffe_components::kit::base::OverlayNode::surfaces(window, cx)
            .into_iter()
            .find(|(depth, _)| *depth == 1)
            .map(|(_, bounds)| bounds)
    });
    let list = list.unwrap_or_else(|| panic!("the Select list opens"));
    let content = vcx.update(|window, _| window.find("link-content").bounds());
    // Its last option, near the bottom of the list.
    let at = point(
        list.origin.x + px(30.),
        list.origin.y + list.size.height - px(16.),
    );
    assert!(
        !content.contains(&at),
        "the option picked lies outside the popover's bounds"
    );
    vcx.update(|window, cx| window.drag(at, at, cx));
    vcx.run_until_parked();
    assert!(open(vcx, "link-content"), "a Select pick keeps the popover");
    assert!(
        vcx.update(|window, cx| {
            window.render_frame(cx);
            guiraffe_components::kit::base::OverlayNode::surfaces(window, cx)
                .iter()
                .all(|(depth, _)| *depth == 0)
        }),
        "the pick closes the list"
    );

    // The nested popover: a press inside it keeps both.
    click(vcx, "inner-trigger");
    assert!(open(vcx, "inner-content"));
    click(vcx, "inner-content");
    assert!(
        open(vcx, "inner-content"),
        "a press in the nested popover keeps it"
    );
    assert!(open(vcx, "link-content"), "and its parent");
}

#[guiraffe_gpui::test]
fn a_press_outside_the_stack_closes_all_of_it(cx: &mut TestAppContext) {
    let (vcx, _, _) = mount(cx);
    open_editor(vcx);
    click(vcx, "inner-trigger");
    assert!(open(vcx, "inner-content"));
    click(vcx, "outside");
    assert!(!open(vcx, "inner-content"));
    assert!(
        !open(vcx, "link-content"),
        "a press outside the stack closes it all"
    );

    open_editor(vcx);
    click(vcx, "via");
    assert!(open(vcx, "popup-menu"));
    click(vcx, "outside");
    assert!(!open(vcx, "popup-menu"));
    assert!(!open(vcx, "link-content"));
}

#[guiraffe_gpui::test]
fn escape_unwinds_one_level_at_a_time_and_focus_returns(cx: &mut TestAppContext) {
    let (vcx, _, trigger) = mount(cx);
    // From the keyboard, so focus returns to the trigger.
    vcx.update(|window, cx| trigger.focus(window, cx));
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(open(vcx, "link-content"));

    // Dropdown, then its submenu, from the keyboard.
    click(vcx, "via");
    vcx.simulate_keystrokes("down down right");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("popup-menu").len()
        }),
        2,
        "menu and submenu"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("popup-menu").len()
        }),
        1,
        "Escape closes the submenu alone"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!open(vcx, "popup-menu"), "then the menu");
    assert!(open(vcx, "link-content"), "the popover stays");

    // The nested popover, then the popover itself.
    click(vcx, "inner-trigger");
    assert!(open(vcx, "inner-content"));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        !open(vcx, "inner-content"),
        "Escape closes the nested popover"
    );
    assert!(open(vcx, "link-content"), "but not its parent");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        !open(vcx, "link-content"),
        "the next Escape closes the popover"
    );
    assert!(
        vcx.update(|window, _| trigger.is_focused(window)),
        "focus returns to the trigger"
    );
}
