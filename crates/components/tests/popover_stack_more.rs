//! Issue 279, review follow-ups: lists opened from the keyboard, a Combobox, a context menu and
//! a dropdown opened while focus is elsewhere all count as inside the popover they lie in; a
//! sibling's list does not.
use std::{cell::RefCell, rc::Rc};

use guiraffe_gpui::{
    AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Styled, TestAppContext, TestSupportExt, VisualTestContext,
    Window,
    base::OverlayNode,
    component::button::Button,
    component::combobox::{Combobox, ComboboxState},
    component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    component::popover::Popover,
    component::select::{Select, SelectState},
    div, point, px,
    test::TestWindowExt,
};

type Log = Rc<RefCell<Vec<&'static str>>>;
type Options = Vec<&'static str>;

const OPTIONS: [&str; 12] = [
    "Linear", "Exp", "Log", "Sine", "Square", "Ramp", "Step", "Random", "Hold", "Glide", "Pulse",
    "Noise",
];

struct Host {
    select: Entity<SelectState<Options>>,
    combo: Entity<ComboboxState<Options>>,
    sibling: Entity<SelectState<Options>>,
    elsewhere: FocusHandle,
    log: Log,
}

fn item(log: &Log, label: &'static str) -> PopupMenuItem {
    let log = log.clone();
    PopupMenuItem::new(label).on_click(move |_, _, _| log.borrow_mut().push(label))
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (select, combo, log) = (self.select.clone(), self.combo.clone(), self.log.clone());
        div()
            .size_full()
            .child(
                Popover::new("editor")
                    .trigger(Button::new("editor-trigger").label("Edit"))
                    .content(move |_, _, _| {
                        let (menu_log, ctx_log) = (log.clone(), log.clone());
                        div()
                            .id("editor-content")
                            .test_support()
                            .w(px(220.))
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(Select::new(&select).w(px(160.)))
                            .child(Combobox::new(&combo).w(px(160.)))
                            .child(
                                div()
                                    .id("ctx")
                                    .test_support()
                                    .w(px(160.))
                                    .h(px(24.))
                                    .context_menu(move |menu, _, _| {
                                        ["Copy", "Cut", "Paste", "Delete", "Rename", "Reset"]
                                            .into_iter()
                                            .fold(menu, |menu, label| {
                                                menu.item(item(&ctx_log, label))
                                            })
                                    }),
                            )
                            .child(
                                Popover::new("inner")
                                    .trigger(Button::new("inner-trigger").label("Inner"))
                                    .content(|_, _, _| {
                                        div()
                                            .id("inner-content")
                                            .test_support()
                                            .w(px(140.))
                                            .h(px(260.))
                                    }),
                            )
                            .child(
                                Button::new("via")
                                    .label("Via")
                                    .dropdown_menu(move |menu, _, _| {
                                        menu.item(item(&menu_log, "Env"))
                                    }),
                            )
                    }),
            )
            // Not in the popover: a sibling Select and something focusable.
            .child(
                div()
                    .absolute()
                    .top(px(20.))
                    .left(px(420.))
                    .w(px(160.))
                    .child(Select::new(&self.sibling).w(px(160.))),
            )
            .child(
                div()
                    .id("elsewhere")
                    .test_support()
                    .absolute()
                    .top(px(560.))
                    .left(px(560.))
                    .w(px(30.))
                    .h(px(30.))
                    .track_focus(&self.elsewhere),
            )
    }
}

struct Mounted<'a> {
    vcx: &'a mut VisualTestContext,
    select: Entity<SelectState<Options>>,
    combo: Entity<ComboboxState<Options>>,
    sibling: Entity<SelectState<Options>>,
    elsewhere: FocusHandle,
    log: Log,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_gpui::component::init(cx);
        guiraffe_components::init(cx);
    });
    let log = Log::default();
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let select = cx.new(|cx| SelectState::new(OPTIONS.to_vec(), None, window, cx));
        let combo = cx.new(|cx| ComboboxState::new(OPTIONS.to_vec(), Vec::new(), window, cx));
        let sibling = cx.new(|cx| SelectState::new(OPTIONS.to_vec(), None, window, cx));
        let elsewhere = cx.focus_handle();
        parts = Some((
            select.clone(),
            combo.clone(),
            sibling.clone(),
            elsewhere.clone(),
        ));
        Host {
            select,
            combo,
            sibling,
            elsewhere,
            log: log.clone(),
        }
    });
    let (select, combo, sibling, elsewhere) = parts.unwrap_or_else(|| panic!("mounted"));
    vcx.update(|window, cx| window.render_frame(cx));
    Mounted {
        vcx,
        select,
        combo,
        sibling,
        elsewhere,
        log,
    }
}

impl Mounted<'_> {
    fn editor_open(&mut self) -> bool {
        self.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("editor-content").is_some()
        })
    }

    fn open_editor(&mut self) {
        self.vcx
            .update(|window, cx| window.click("editor-trigger", cx));
        self.vcx.run_until_parked();
        assert!(self.editor_open(), "the popover opens");
    }

    fn content(&mut self) -> Bounds<Pixels> {
        self.vcx
            .update(|window, _| window.find("editor-content").bounds())
    }

    /// The open overlay surfaces at `depth`, as last painted.
    fn surfaces(&mut self, depth: usize) -> Vec<Bounds<Pixels>> {
        self.vcx.update(|window, cx| {
            window.render_frame(cx);
            OverlayNode::surfaces(window, cx)
                .into_iter()
                .filter(|(d, _)| *d == depth)
                .map(|(_, bounds)| bounds)
                .collect()
        })
    }

    /// Presses near the bottom of `surface`, asserting the point is outside the popover.
    fn press_low_in(&mut self, surface: Bounds<Pixels>) {
        let at = point(
            surface.origin.x + px(30.),
            surface.origin.y + surface.size.height - px(16.),
        );
        let content = self.content();
        assert!(!content.contains(&at), "{at:?} lies in {content:?}");
        self.vcx.update(|window, cx| window.drag(at, at, cx));
        self.vcx.run_until_parked();
    }
}

#[guiraffe_gpui::test]
fn a_select_opened_from_the_keyboard_is_inside_the_popover(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    let select = m.select.clone();
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(select.read(cx), cx);
        handle.focus(window, cx)
    });
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("down");
    m.vcx.run_until_parked();
    let lists = m.surfaces(1);
    assert_eq!(
        lists.len(),
        1,
        "Down opens the list as an overlay of the popover"
    );
    m.press_low_in(lists[0]);
    assert!(m.editor_open(), "a pick in it keeps the popover");
    assert!(m.surfaces(1).is_empty(), "and closes the list");
}

#[guiraffe_gpui::test]
fn a_combobox_opened_from_the_keyboard_is_inside_the_popover(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    let combo = m.combo.clone();
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(combo.read(cx), cx);
        handle.focus(window, cx)
    });
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("down");
    m.vcx.run_until_parked();
    let lists = m.surfaces(1);
    assert_eq!(
        lists.len(),
        1,
        "Down opens the list as an overlay of the popover"
    );
    m.press_low_in(lists[0]);
    assert!(m.editor_open(), "a pick in it keeps the popover");
}

#[guiraffe_gpui::test]
fn a_context_menu_opened_inside_the_popover_is_inside_it(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    m.vcx.update(|window, cx| window.right_click("ctx", cx));
    m.vcx.run_until_parked();
    let menus = m.surfaces(1);
    assert_eq!(menus.len(), 1, "the context menu belongs to the popover");
    m.press_low_in(menus[0]);
    assert_eq!(*m.log.borrow(), vec!["Reset"], "its last item was picked");
    assert!(m.editor_open(), "the pick keeps the popover");
}

#[guiraffe_gpui::test]
fn a_dropdown_opened_while_focus_is_outside_is_still_inside(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    let elsewhere = m.elsewhere.clone();
    m.vcx.update(|window, cx| elsewhere.focus(window, cx));
    m.vcx.run_until_parked();
    assert!(m.editor_open());
    // A press on a Button does not move focus, so it stays outside the popover.
    m.vcx.update(|window, cx| window.click("via", cx));
    m.vcx.run_until_parked();
    // The dropdown's popover and its menu, both under the editor by where the trigger is.
    let menus = m.surfaces(1);
    assert!(!menus.is_empty(), "the dropdown belongs to the popover");
    m.press_low_in(menus[menus.len() - 1]);
    assert_eq!(*m.log.borrow(), vec!["Env"]);
    assert!(m.editor_open(), "the pick keeps the popover");
}

#[guiraffe_gpui::test]
fn a_press_on_a_sibling_list_closes_the_popover(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    let sibling = m.sibling.clone();
    m.vcx.update(|window, cx| {
        let handle = guiraffe_gpui::Focusable::focus_handle(sibling.read(cx), cx);
        handle.focus(window, cx)
    });
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("down");
    m.vcx.run_until_parked();
    assert!(
        m.editor_open(),
        "focusing a sibling does not close the popover"
    );
    let roots = m.surfaces(0);
    let content = m.content();
    let list = roots
        .into_iter()
        .find(|bounds| !bounds.intersects(&content))
        .unwrap_or_else(|| panic!("the sibling's list is a root overlay"));
    m.press_low_in(list);
    assert!(
        !m.editor_open(),
        "a press on a sibling's list is outside the popover"
    );
}

#[guiraffe_gpui::test]
fn a_nested_popover_opened_while_focus_is_outside_is_still_inside(cx: &mut TestAppContext) {
    let mut m = mount(cx);
    m.open_editor();
    let elsewhere = m.elsewhere.clone();
    m.vcx.update(|window, cx| elsewhere.focus(window, cx));
    m.vcx.run_until_parked();
    m.vcx.update(|window, cx| window.click("inner-trigger", cx));
    m.vcx.run_until_parked();
    let inner = m.surfaces(1);
    assert_eq!(
        inner.len(),
        1,
        "the nested popover belongs to the editor by where its trigger is"
    );
    m.press_low_in(inner[0]);
    assert!(
        m.editor_open(),
        "a press in the nested popover keeps the editor"
    );
    assert!(
        m.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("inner-content").is_some()
        }),
        "and the nested popover"
    );
}
