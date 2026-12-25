//! Issue 276: a menu opened from a trigger hands keyboard focus back to the trigger when it
//! closes (WAI-ARIA menu button): on Escape and on choosing an item. A click outside leaves focus
//! with what was clicked, an item action that moves focus keeps it where it put it, and a
//! trigger that is gone by the time the menu closes leaves focus with the window.
use guiraffe_components::kit::Sizable as _;
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::button::Button;
use guiraffe_components::kit::{menu::DropdownMenu, menu::PopupMenuItem};
use guiraffe_gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, Modifiers, MouseButton, ParentElement,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

type Log = Rc<RefCell<Vec<&'static str>>>;

struct Toolbar {
    trigger: FocusHandle,
    other: FocusHandle,
    show_trigger: bool,
    log: Log,
}

impl Render for Toolbar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        let other = self.other.clone();
        let toolbar = cx.weak_entity();
        let trigger = Button::new("tool")
            .with_size(guiraffe_components::kit::Size::Medium)
            .label("Tool")
            .w(px(100.))
            .h(px(30.))
            .track_focus(&self.trigger)
            .dropdown_menu(move |menu, _, _| {
                let pick = log.clone();
                let focus_elsewhere = log.clone();
                let other = other.clone();
                let removed = log.clone();
                let toolbar = toolbar.clone();
                menu.min_w(px(160.))
                    .item(
                        PopupMenuItem::new("Pencil")
                            .on_click(move |_, _, _| pick.borrow_mut().push("Pencil")),
                    )
                    .item(PopupMenuItem::new("Rename").on_click(move |_, window, cx| {
                        focus_elsewhere.borrow_mut().push("Rename");
                        other.focus(window, cx);
                    }))
                    // Removes the trigger while its menu is open and handling the pick.
                    .item(PopupMenuItem::new("Remove").on_click(move |_, _, cx| {
                        removed.borrow_mut().push("Remove");
                        _ = toolbar.update(cx, |toolbar, cx| {
                            toolbar.show_trigger = false;
                            cx.notify();
                        });
                    }))
            });
        div()
            .size_full()
            .child(div().h(px(30.)).when_trigger(self.show_trigger, trigger))
            // Far below the menu, so a press on it lands outside.
            .child(
                div()
                    .id("other")
                    .absolute()
                    .top(px(400.))
                    .left(px(0.))
                    .w(px(100.))
                    .h(px(30.))
                    .track_focus(&self.other),
            )
            // Not focusable: pressing it focuses nothing.
            .child(
                div()
                    .id("blank")
                    .absolute()
                    .top(px(400.))
                    .left(px(300.))
                    .w(px(100.))
                    .h(px(30.)),
            )
    }
}

trait WhenTrigger {
    fn when_trigger(self, show: bool, trigger: impl IntoElement) -> Self;
}

impl WhenTrigger for guiraffe_gpui::Div {
    fn when_trigger(self, show: bool, trigger: impl IntoElement) -> Self {
        if show { self.child(trigger) } else { self }
    }
}

struct Mounted<'a> {
    vcx: &'a mut VisualTestContext,
    view: guiraffe_gpui::Entity<Toolbar>,
    trigger: FocusHandle,
    other: FocusHandle,
    log: Log,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let log = Log::default();
    let mut parts = None;
    let (view, vcx) = cx.add_window_view(|_, cx| {
        let trigger = cx.focus_handle().tab_stop(true);
        let other = cx.focus_handle().tab_stop(true);
        parts = Some((trigger.clone(), other.clone()));
        Toolbar {
            trigger,
            other,
            show_trigger: true,
            log: log.clone(),
        }
    });
    let (trigger, other) = parts.unwrap_or_else(|| panic!("mounted"));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    Mounted {
        vcx,
        view,
        trigger,
        other,
        log,
    }
}

impl Mounted<'_> {
    fn focused(&mut self, handle: &FocusHandle) -> bool {
        let handle = handle.clone();
        self.vcx.update(|window, _| handle.is_focused(window))
    }

    /// Focuses the trigger and opens its menu from the keyboard.
    fn open_by_keyboard(&mut self) {
        let trigger = self.trigger.clone();
        self.vcx.update(|window, cx| trigger.focus(window, cx));
        self.vcx.run_until_parked();
        self.vcx.simulate_keystrokes("enter");
        self.vcx.run_until_parked();
        assert!(
            self.vcx.debug_bounds("Pencil").is_some() || self.menu_open(),
            "Enter on the trigger opens the menu"
        );
        assert!(
            !self.focused(&self.trigger.clone()),
            "the open menu holds focus"
        );
    }

    fn menu_open(&mut self) -> bool {
        let trigger = self.trigger.clone();
        let other = self.other.clone();
        self.vcx.update(|window, cx| {
            window
                .focused(cx)
                .is_some_and(|f| f != trigger && f != other)
        })
    }

    fn press(&mut self, x: f32, y: f32) {
        self.vcx
            .simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        self.vcx
            .simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        self.vcx.run_until_parked();
    }
}

#[guiraffe_gpui::test]
fn escape_returns_focus_to_the_trigger(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.vcx.simulate_keystrokes("escape");
    m.vcx.run_until_parked();
    assert!(
        m.focused(&m.trigger.clone()),
        "Escape returns focus to the trigger"
    );
    // The trigger works again from the keyboard: Enter reopens the menu.
    m.vcx.simulate_keystrokes("enter");
    m.vcx.run_until_parked();
    assert!(m.menu_open(), "the trigger reopens the menu");
}

#[guiraffe_gpui::test]
fn choosing_an_item_returns_focus_to_the_trigger(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.vcx.simulate_keystrokes("down enter");
    m.vcx.run_until_parked();
    assert_eq!(*m.log.borrow(), vec!["Pencil"]);
    assert!(
        m.focused(&m.trigger.clone()),
        "choosing an item returns focus to the trigger"
    );
}

/// A press does not focus a Button, so a menu opened with the pointer returns focus to what had
/// it before the press (no focus ring appears on the trigger after a mouse pick).
#[guiraffe_gpui::test]
fn a_mouse_opened_menu_returns_focus_to_where_it_was(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    let other = m.other.clone();
    m.vcx.update(|window, cx| other.focus(window, cx));
    m.press(10., 10.);
    assert!(m.menu_open(), "a click on the trigger opens the menu");
    m.vcx.simulate_keystrokes("escape");
    m.vcx.run_until_parked();
    assert!(m.focused(&other), "Escape returns focus to where it was");
    m.press(10., 10.);
    m.vcx.simulate_keystrokes("down enter");
    m.vcx.run_until_parked();
    assert_eq!(*m.log.borrow(), vec!["Pencil"]);
    assert!(m.focused(&other), "a pick returns focus to where it was");
}

#[guiraffe_gpui::test]
fn an_action_that_moves_focus_keeps_it(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.vcx.simulate_keystrokes("down down enter");
    m.vcx.run_until_parked();
    assert_eq!(*m.log.borrow(), vec!["Rename"]);
    assert!(
        m.focused(&m.other.clone()),
        "the focus the action set is not taken back"
    );
}

#[guiraffe_gpui::test]
fn a_click_outside_leaves_focus_with_what_was_clicked(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.press(10., 410.);
    assert!(
        m.focused(&m.other.clone()),
        "the clicked focusable keeps the focus the press gave it"
    );
    assert!(!m.menu_open(), "the menu closed");
}

#[guiraffe_gpui::test]
fn a_click_on_nothing_focusable_returns_focus_to_the_trigger(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.press(310., 410.);
    assert!(
        m.focused(&m.trigger.clone()),
        "nothing took focus, so it goes back where the menu came from"
    );
}

/// The open menu removes its own trigger (its "Remove" item), so the menu demonstrably handles
/// the keys. The trigger's handle is the app's (`track_focus`): GPUI keeps focus on a handle its
/// owner still holds even while nothing draws it (the window's focus path is empty and its
/// focus-lost listeners run), so focus is the app's to move, and returns if it draws the
/// trigger again.
#[guiraffe_gpui::test]
fn a_removed_trigger_with_an_app_handle_leaves_focus_to_the_app(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_by_keyboard();
    m.vcx.simulate_keystrokes("down down down");
    m.vcx.run_until_parked();
    assert!(
        m.menu_open(),
        "the menu is open and focused before the pick"
    );
    m.vcx.simulate_keystrokes("enter");
    m.vcx.run_until_parked();
    assert_eq!(*m.log.borrow(), vec!["Remove"], "the menu handled the pick");
    let view = m.view.clone();
    assert!(!m.vcx.update(|_, cx| view.read(cx).show_trigger));
    m.vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        m.focused(&m.trigger.clone()),
        "focus is the app's undrawn trigger handle, not the closed menu"
    );
    m.vcx.simulate_keystrokes("enter");
    m.vcx.run_until_parked();
    assert!(!m.menu_open(), "an undrawn trigger opens nothing");
    // Drawn again, the trigger has focus and works from the keyboard.
    m.vcx.update(|_, cx| {
        view.update(cx, |toolbar, cx| {
            toolbar.show_trigger = true;
            cx.notify();
        })
    });
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("enter");
    m.vcx.run_until_parked();
    assert!(m.menu_open(), "the redrawn trigger reopens its menu");
}

/// A trigger Button with its own focus handle, removed by the pick: the handle goes with the
/// Button, so the window is left with no focus at all rather than a dead trigger or menu.
struct Removable {
    show: bool,
}

impl Render for Removable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        div().size_full().when_trigger(
            self.show,
            Button::new("tool")
                .with_size(guiraffe_components::kit::Size::Medium)
                .label("Tool")
                .dropdown_menu(move |menu, _, _| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new("Pencil")).item(
                        PopupMenuItem::new("Remove").on_click(move |_, _, cx| {
                            _ = this.update(cx, |this, cx| {
                                this.show = false;
                                cx.notify();
                            });
                        }),
                    )
                }),
        )
    }
}

#[guiraffe_gpui::test]
fn a_removed_trigger_with_its_own_handle_leaves_the_window_without_focus(cx: &mut TestAppContext) {
    use guiraffe_gpui::test::TestWindowExt;
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let (view, vcx) = cx.add_window_view(|_, _| Removable { show: true });
    vcx.update(|window, cx| {
        window.render_frame(cx);
        for _ in 0..8 {
            if window.find("tool").focused() == Some(true) {
                break;
            }
            window.focus_next(cx);
            window.render_frame(cx);
        }
        assert_eq!(window.find("tool").focused(), Some(true));
        window.press("enter", cx);
        assert_ne!(
            window.find("tool").focused(),
            Some(true),
            "the menu holds focus"
        );
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    vcx.run_until_parked();
    assert!(
        !vcx.update(|_, cx| view.read(cx).show),
        "the menu handled the pick: the trigger is gone"
    );
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.focused(cx).is_none(), "the window keeps no focus");
    });
}

/// Passage's shape (#1828): a Button with no caller-owned focus handle, reached with Tab, opened
/// with Enter, checked through the element tree, and keys pressed without parking in between.
struct OwnHandle;

impl Render for OwnHandle {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            Button::new("tool")
                .with_size(guiraffe_components::kit::Size::Medium)
                .label("Tool")
                .dropdown_menu(|menu, _, _| {
                    menu.item(PopupMenuItem::new("Pencil"))
                        .item(PopupMenuItem::new("Brush"))
                }),
        )
    }
}

#[guiraffe_gpui::test]
fn a_button_with_its_own_focus_handle_gets_focus_back(cx: &mut TestAppContext) {
    use guiraffe_gpui::test::TestWindowExt;
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let (_, vcx) = cx.add_window_view(|_, _| OwnHandle);
    vcx.update(|window, cx| {
        window.render_frame(cx);
        for _ in 0..8 {
            if window.find("tool").focused() == Some(true) {
                break;
            }
            window.focus_next(cx);
            window.render_frame(cx);
        }
        assert_eq!(
            window.find("tool").focused(),
            Some(true),
            "Tab reaches the trigger"
        );
        window.press("enter", cx);
        assert_ne!(
            window.find("tool").focused(),
            Some(true),
            "the menu holds focus"
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert_eq!(window.find("tool").focused(), Some(true), "Escape");
        window.press("enter", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("tool").focused(), Some(true), "a pick");
    });
}

/// Select keeps the same contract: Escape and a pick return focus to the select's trigger.
struct SelectHost {
    select: guiraffe_gpui::Entity<guiraffe_components::kit::select::SelectState<Vec<&'static str>>>,
}

impl Render for SelectHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(guiraffe_components::kit::select::Select::new(&self.select).w(px(160.)))
    }
}

#[guiraffe_gpui::test]
fn select_returns_focus_to_its_trigger(cx: &mut TestAppContext) {
    use guiraffe_gpui::{AppContext as _, Focusable as _};
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
    });
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let select = cx.new(|cx| {
            guiraffe_components::kit::select::SelectState::new(
                vec!["Apple", "Banana"],
                None,
                window,
                cx,
            )
        });
        built = Some(select.clone());
        SelectHost { select }
    });
    let select = built.unwrap_or_else(|| panic!("select"));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let trigger = vcx.update(|_, cx| select.focus_handle(cx));
    vcx.update(|window, cx| trigger.focus(window, cx));
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| trigger.is_focused(window)));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let open = vcx.update(|_, cx| select.focus_handle(cx));
    assert_ne!(open, trigger, "the open list holds focus");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| trigger.is_focused(window)), "Escape");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("down enter");
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| trigger.is_focused(window)), "a pick");
}
